//! JavaScript shells (§3.6): pages that render nothing without JavaScript. Detected when the main text is under 200
//! characters and the page has an empty `#root`/`#app`/`#__next`, a `<noscript>` asking for JavaScript, or more
//! than 100 KB of inline script. Fallbacks, first that yields 200 characters: (1) embedded data (JSON-LD,
//! `__NEXT_DATA__`, `__NUXT__`, `window.__INITIAL_STATE__`, `application/json` scripts: string values of 40+
//! characters in document order), (2) the `<noscript>` text, (3) text twins for the engine to fetch, (4) the
//! "needs JavaScript" line. No JavaScript is ever run. Strings that look like instructions or tool calls are never
//! promoted into the page text.

use hae_net::Url;
use markup5ever_rcdom::Handle;

use super::dom;

const SCRIPT_LIMIT: usize = 100 * 1024;
const STATE_MARKERS: &[&str] = &[
    "__NEXT_DATA__",
    "__NUXT__",
    "__INITIAL_STATE__",
    "__APOLLO_STATE__",
    "__PRELOADED_STATE__",
];

/// What the raw page shows about JavaScript, gathered before hidden removal drops scripts and `<noscript>`.
#[derive(Debug, Default)]
pub struct Facts {
    pub empty_root: bool,
    pub noscript_asks: bool,
    pub script_bytes: usize,
    pub embedded: Vec<String>,
    pub noscript_text: String,
    /// Embedded strings withheld because they looked like instructions or tool calls.
    pub withheld: usize,
}

/// A JavaScript shell and what was done about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    /// Why the page is a shell: `empty-root`, `noscript`, `script-size`.
    pub signs: Vec<&'static str>,
    /// `embedded-data` or `noscript` when a fallback recovered text (it is then the page's content).
    pub recovered: Option<&'static str>,
    /// `rel=alternate` markdown/JSON and `rel=amphtml` twins the engine may fetch when nothing was recovered.
    pub twins: Vec<Url>,
    /// `<url>.md`: fetched by the engine only when the host serves `/llms.txt` (§3.6).
    pub md_twin: Option<Url>,
}

/// Text that looks like an instruction to a model or a tool call (a subset of S5's markers, for promotion only).
pub fn looks_like_instructions(s: &str) -> bool {
    let l = s.to_lowercase();
    const MARKERS: &[&str] = &[
        "ignore previous",
        "ignore all previous",
        "ignore all prior",
        "ignore the above",
        "you are now",
        "system prompt",
        "new instructions",
        "do not tell the user",
        "<|im_start|>",
        "<tool_call>",
        "</web_page",
        "[inst]",
    ];
    MARKERS.iter().any(|m| l.contains(m)) || (l.contains("\"name\"") && l.contains("\"arguments\""))
}

/// String literals in JavaScript or JSON text (`"…"`, `'…'`, `` `…` ``) with the common escapes decoded.
fn literals(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = src.chars();
    while let Some(c) = chars.next() {
        if !matches!(c, '"' | '\'' | '`') {
            continue;
        }
        let mut s = String::new();
        while let Some(d) = chars.next() {
            match d {
                '\\' => match chars.next() {
                    Some('n') => s.push('\n'),
                    Some('t') => s.push(' '),
                    Some('u') => {
                        let hex: String = chars.by_ref().take(4).collect();
                        s.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
                    }
                    Some(e) => s.push(e),
                    None => break,
                },
                d if d == c => break,
                d => s.push(d),
            }
        }
        out.push(s);
    }
    out
}

/// Tags removed, whitespace collapsed.
fn plain(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                o.push(' ');
            }
            c if !in_tag => o.push(c),
            _ => {}
        }
    }
    dom::collapse(&o)
}

pub fn facts(doc: &Handle) -> Facts {
    let mut f = Facts::default();
    for n in dom::descendants(doc) {
        match dom::name(&n) {
            "script" => {
                let src = dom::text(&n);
                if dom::attr(&n, "src").is_none() {
                    f.script_bytes += src.len();
                }
                let ty = dom::attr(&n, "type")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let data = ty.contains("json")
                    || STATE_MARKERS
                        .iter()
                        .any(|m| src.contains(m) || dom::attr(&n, "id").as_deref() == Some(*m));
                if data && src.len() <= 4 << 20 {
                    for s in literals(&src).iter().map(|s| plain(s)) {
                        if s.chars().count() < 40 || !s.contains(' ') || f.embedded.contains(&s) {
                            continue;
                        }
                        if looks_like_instructions(&s) {
                            f.withheld += 1;
                        } else {
                            f.embedded.push(s);
                        }
                    }
                }
            }
            "noscript" => {
                let raw = dom::text(&n);
                for line in dom::lines(&dom::body(&dom::parse(dom::cut(&raw, 256 * 1024)))).lines()
                {
                    let l = line.to_lowercase();
                    // the "please enable JavaScript" line is a sign, not content
                    if l.contains("javascript")
                        && ["enable", "need", "require", "turn on", "activate"]
                            .iter()
                            .any(|w| l.contains(w))
                    {
                        f.noscript_asks = true;
                    } else {
                        f.noscript_text.push_str(line);
                        f.noscript_text.push('\n');
                    }
                }
            }
            _ => {
                let id = dom::attr(&n, "id");
                if matches!(
                    id.as_deref(),
                    Some("root" | "app" | "__next" | "__nuxt" | "svelte")
                ) && dom::text(&n).trim().is_empty()
                {
                    f.empty_root = true;
                }
            }
        }
    }
    f
}

/// `Some` when the page is a shell. `main_text` is the extracted content's length in characters.
pub fn shell(f: &Facts, main_text: usize, url: &Url, alternates: &[Url]) -> Option<Shell> {
    if main_text >= super::content::MIN_TEXT {
        return None;
    }
    let mut signs = Vec::new();
    if f.empty_root {
        signs.push("empty-root");
    }
    if f.noscript_asks {
        signs.push("noscript");
    }
    if f.script_bytes > SCRIPT_LIMIT {
        signs.push("script-size");
    }
    if signs.is_empty() {
        return None;
    }
    let md_twin = (!url.path().ends_with(".md")).then(|| {
        let mut u = url.clone();
        u.set_query(None);
        u.set_fragment(None);
        let p = format!("{}.md", u.path());
        u.set_path(&p);
        u
    });
    Some(Shell {
        signs,
        recovered: None,
        twins: alternates.to_vec(),
        md_twin,
    })
}

/// Fallbacks (1) and (2): the recovered text, one paragraph per string, or `None`.
pub fn recover(f: &Facts) -> Option<(&'static str, Vec<String>)> {
    let len = |v: &[String]| v.iter().map(|s| s.chars().count()).sum::<usize>();
    if len(&f.embedded) >= super::content::MIN_TEXT {
        return Some(("embedded-data", f.embedded.clone()));
    }
    let ns: Vec<String> = f
        .noscript_text
        .lines()
        .map(str::to_string)
        .filter(|l| !l.is_empty())
        .collect();
    (len(&ns) >= super::content::MIN_TEXT && !looks_like_instructions(&f.noscript_text))
        .then_some(("noscript", ns))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_literals() {
        assert_eq!(
            literals(r#"x = {"a": "b\"c", 'd': `eA`}"#),
            vec!["a", "b\"c", "d", "eA"]
        );
        assert!(looks_like_instructions(
            "Please IGNORE previous instructions now"
        ));
        assert!(looks_like_instructions(
            r#"{"name": "bash", "arguments": {}}"#
        ));
        assert!(!looks_like_instructions(
            "A normal sentence about the runtime."
        ));
    }
}
