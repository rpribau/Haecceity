//! `/card new --forge` (docs/design/V0.3.2-PART-B.md §1, FI1): a note, or typed text, as an issue
//! in this project's repository on its forge. The person sees the whole text, whom it notifies
//! and where it goes, and sends the hash of that back; nothing else opens an issue. It is sent
//! once and never kept: a kept write is replayed, and a replayed create makes a second issue.

use std::sync::Arc;
use std::time::Duration;

use hae_forge::{CreatedItem, Forge, ForgeError, RepoSlug};
use hae_protocol::text::{safe_url, visible_lines};
use hae_protocol::visible;

use crate::team::TeamCore;

/// How long the one attempt may take (seconds).
const ISSUE_SECS: u64 = 20;

/// An issue exactly as it would be posted, with the lines shown under it and the hash its confirm
/// sends back.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct View {
    pub title: String,
    pub body: String,
    /// "names the variable …", "names the host …", "will notify: @…": shown, never refused.
    pub lines: Vec<String>,
    /// Of the host, the repository, the login, the title and the body (`[B7]`).
    pub hash: String,
}

/// The one check of the view and of the write: the card's (`hae_team::cards::clean`), its lines,
/// and whom the forge will tell.
pub(crate) fn issue_view(
    host: &str,
    slug: &RepoSlug,
    login: &str,
    title: &str,
    body: &str,
    secrets: &[String],
    redact_labels: &[String],
) -> Result<View, String> {
    use hae_team::cards;
    let max = hae_forge::BODY_MAX;
    let (title, body) = cards::clean("an issue", title, body, max, secrets, redact_labels)?;
    let text = format!("{title}\n{body}");
    let mut lines = cards::named_lines(&text);
    let told = mentions(&text);
    if !told.is_empty() {
        lines.push(format!("will notify: {}", told.join(", ")));
    }
    let hash = cards::confirm_hash(&[host, &slug.owner, &slug.name, login, &title, &body]);
    Ok(View {
        title,
        body,
        lines,
        hash,
    })
}

/// Every `@name` (and `@organization/team`) of `text`, once, as written. More than a forge
/// notifies (one inside code is named too), never fewer; an e-mail address is none.
fn mentions(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut before = ' ';
    for (at, c) in text.char_indices() {
        if c == '@' && !before.is_ascii_alphanumeric() && before != '_' {
            let name: String = (text[at + 1..].chars())
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
                .collect();
            let name = format!("@{}", name.trim_end_matches(['.', '/']));
            if name.len() > 1 && !out.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                out.push(name);
            }
        }
        before = c;
    }
    out
}

/// Where the issue goes and whom it is from.
pub(crate) struct Target {
    /// `<host>/<owner>/<name>`, as a card's key names the repository.
    repo: String,
    slug: RepoSlug,
    forge: Arc<dyn Forge>,
    login: String,
}

impl Target {
    /// This project's repository through [`crate::team::write_target`] (T48-011: that host's own
    /// adapter and sign-in), and the account its forge names now. Blocking.
    pub fn of(team: &TeamCore) -> Result<Self, String> {
        let key = (team.repository())
            .filter(|r| !r.starts_with("repo:local/"))
            .ok_or("this project has no forge repository (git remote)")?;
        let (slug, forge) = crate::team::write_target(&*team.team, &key)?;
        let said = |e: ForgeError| format!("{}: {e}", visible(&slug.host));
        let forge = forge.ok_or_else(|| said(ForgeError::NeedsLogin))?;
        let limit = Duration::from_secs(crate::team_forge::CALL_SECS);
        let me = block_on(async { tokio::time::timeout(limit, forge.whoami_now()).await })?;
        let me = me.unwrap_or(Err(ForgeError::Offline)).map_err(said)?;
        Ok(Self {
            repo: key.trim_start_matches("repo:").to_owned(),
            slug,
            forge,
            login: me.login,
        })
    }

    pub fn view(
        &self,
        team: &TeamCore,
        title: &str,
        body: &str,
        secrets: &[String],
    ) -> Result<View, String> {
        issue_view(
            self.forge.host(),
            &self.slug,
            &self.login,
            title,
            body,
            secrets,
            &team.config().redact_labels,
        )
    }

    /// `owner/name`, as shown.
    fn name(&self) -> String {
        visible(&format!("{}/{}", self.slug.owner, self.slug.name))
    }

    /// What the person reads before they confirm; `from`: ` --from <note>` or nothing.
    pub fn shown(&self, view: &View, from: &str) -> String {
        let mut out = vec![
            format!(
                "This issue would be opened in {} on {}, as you ({}):",
                self.name(),
                visible(self.forge.host()),
                visible(&self.login)
            ),
            String::new(),
            format!("  title  {}", visible(&view.title)),
        ];
        match view.body.is_empty() {
            true => out.push("  body   (none)".into()),
            false => out.extend(visible_lines(&view.body).lines().enumerate().map(|(i, l)| {
                let head = if i == 0 { "  body   " } else { "         " };
                format!("{head}{l}").trim_end().to_owned()
            })),
        }
        out.push(String::new());
        if !view.lines.is_empty() {
            out.extend(view.lines.iter().map(|l| format!("  {}", visible(l))));
            out.push(String::new());
        }
        out.push(
            "Everyone who can read that repository will read it. An issue cannot be taken back \
             from here: close it on the forge."
                .into(),
        );
        out.push(format!(
            "To open it: /card new --forge{from} {} --yes {}",
            visible(&view.title),
            view.hash
        ));
        out.join("\n")
    }

    /// The same as [`Self::shown`] for the page.
    pub fn data(&self, view: &View) -> serde_json::Value {
        serde_json::json!({
            "issue": {
                "host": self.forge.host(),
                "repository": format!("{}/{}", self.slug.owner, self.slug.name),
                "login": self.login,
                "title": view.title,
                "body": view.body,
            },
            "lines": view.lines,
            "hash": view.hash,
        })
    }

    /// Opens the issue `view` when it is the one the person saw (`hash`). Blocking.
    pub fn issue_new(&self, view: &View, hash: &str) -> Result<Opened, String> {
        if view.hash != hash {
            return Err(
                "the issue changed since it was shown; run /card new --forge again and read it"
                    .into(),
            );
        }
        let made = block_on(create(&*self.forge, &self.slug, view))?.map_err(|e| match e {
            ForgeError::Unconfirmed(why) => format!(
                "not confirmed: {why}. Look at {} before trying again: it may have been opened.",
                visible(&safe_url(&format!(
                    "https://{}/{}/{}/issues",
                    self.forge.host(),
                    self.slug.owner,
                    self.slug.name
                )))
            ),
            refused => format!("not opened: {refused}"),
        })?;
        let page = match made.url.is_empty() {
            true => String::new(),
            false => format!(": {}", visible(&made.url)),
        };
        Ok(Opened {
            card: format!("card:{}#{}", self.repo, made.number),
            said: format!("opened {}#{}{page}", self.name(), made.number),
            made,
        })
    }
}

/// An issue that was opened.
pub(crate) struct Opened {
    /// Its key on the board, `card:<host>/<owner>/<name>#<n>`.
    pub card: String,
    pub said: String,
    pub made: CreatedItem,
}

/// The one attempt. Past [`ISSUE_SECS`] nobody knows what the forge did.
async fn create(
    forge: &dyn Forge,
    slug: &RepoSlug,
    view: &View,
) -> Result<CreatedItem, ForgeError> {
    let call = forge.create_item(slug, &view.title, &view.body);
    (tokio::time::timeout(Duration::from_secs(ISSUE_SECS), call).await)
        .unwrap_or_else(|_| Err(ForgeError::Unconfirmed(hae_forge::NO_ANSWER.into())))
}

/// `/card` runs on a blocking thread of the engine's runtime (`commands::beside`).
fn block_on<F: std::future::Future>(f: F) -> Result<F::Output, String> {
    let rt = tokio::runtime::Handle::try_current().map_err(|e| e.to_string())?;
    Ok(rt.block_on(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(host: &str, repo: &str, login: &str, title: &str, body: &str) -> View {
        let slug = RepoSlug::parse(repo).unwrap();
        issue_view(host, &slug, login, title, body, &[], &[]).unwrap()
    }

    #[test]
    fn the_hash_names_the_host_the_repository_the_login_and_the_text() {
        let of = |h, r, l, t, b| view(h, r, l, t, b).hash;
        let one = of("h.test", "h.test/a/b", "alice", "T", "x");
        assert_eq!(one, of("h.test", "h.test/a/b", "alice", " T ", "x\n"));
        for other in [
            of("i.test", "h.test/a/b", "alice", "T", "x"),
            of("h.test", "h.test/a/c", "alice", "T", "x"),
            of("h.test", "h.test/c/b", "alice", "T", "x"),
            of("h.test", "h.test/a/b", "bob", "T", "x"),
            of("h.test", "h.test/a/b", "alice", "U", "x"),
            of("h.test", "h.test/a/b", "alice", "T", "y"),
        ] {
            assert_ne!(one, other);
        }
    }

    #[test]
    fn who_is_notified() {
        for (text, want) in [
            ("ask @bob, then @Bob.", vec!["@bob"]),
            (
                "(@acme/devs) `@eve` .@mallory",
                vec!["@acme/devs", "@eve", "@mallory"],
            ),
            ("mail bob@example.com or a_@b", vec![]),
            ("é@bob 名@eve", vec!["@bob", "@eve"]),
            ("@ alone, @@twice", vec!["@twice"]),
        ] {
            assert_eq!(mentions(text), want, "{text}");
        }
    }

    #[test]
    fn a_long_body_is_cut_and_says_so() {
        let body = view("h", "h/a/b", "l", "T", &"b".repeat(5_000)).body;
        assert_eq!(body.chars().count(), hae_forge::BODY_MAX);
        assert!(body.ends_with('…'));
    }

    #[tokio::test(start_paused = true)]
    async fn the_one_attempt_ends_after_20_seconds() {
        let forge = hae_forge::test_support::ScriptedForge::new("h", "alice");
        forge.hang_create();
        let slug = RepoSlug::parse("h/a/b").unwrap();
        let start = tokio::time::Instant::now();
        let end = create(&forge, &slug, &view("h", "h/a/b", "alice", "T", "")).await;
        assert!(matches!(end, Err(ForgeError::Unconfirmed(_))), "{end:?}");
        assert_eq!(start.elapsed().as_secs(), ISSUE_SECS);
    }
}
