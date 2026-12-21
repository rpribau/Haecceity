//! Install identifiers, spelled as Hermes spells them (research `hermes-agent.md` §3.3):
//! `official/<category>/<name>`, `skills-sh/<owner>/<repo>/<skill>`, `owner/repo[/path][@ref]`,
//! `https://…/SKILL.md`, and a local path (`/…`, `./…`, `../…`, `~/…`).

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use reqwest::Url;

/// The repository behind `official/`: its `optional-skills/` folder.
pub const OFFICIAL_OWNER: &str = "NousResearch";
pub const OFFICIAL_REPO: &str = "hermes-agent";
/// `official/` reads this commit (the research's pinned one), never a moving branch.
pub const OFFICIAL_COMMIT: &str = "54c484b4b497bc62cb3436156c5e1349a8c047ec";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Local(PathBuf),
    GitHub {
        owner: String,
        repo: String,
        /// The skill's folder in the repository; empty = the repository root.
        path: String,
        /// Branch, tag or commit; `None` = the default branch.
        reference: Option<String>,
    },
    /// A `SKILL.md` file alone.
    Url(Url),
    SkillsSh {
        owner: String,
        repo: String,
        skill: String,
    },
}

/// A parsed identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub source: Source,
    /// `local`, `github`, `url`, `official`, `skills-sh`.
    pub kind: &'static str,
    /// As the user typed it (re-parsed by `check` and `update`).
    pub identifier: String,
}

impl Parsed {
    /// `official` for `official/`, `local` for a path, `community` for everything fetched.
    pub fn trust_level(&self) -> &'static str {
        match self.kind {
            "official" => "official",
            "local" => "local",
            _ => "community",
        }
    }

    /// The folder name a skill gets when its `SKILL.md` has no `name`.
    pub fn default_name(&self) -> String {
        let last = |s: &str| s.rsplit('/').next().unwrap_or_default().to_owned();
        match &self.source {
            Source::Local(path) => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            Source::GitHub { path, repo, .. } if path.is_empty() => repo.clone(),
            Source::GitHub { path, .. } => last(path),
            Source::SkillsSh { skill, .. } => skill.clone(),
            Source::Url(url) => {
                let segments: Vec<&str> = url.path_segments().into_iter().flatten().collect();
                let parent = segments.len().checked_sub(2).map(|i| segments[i]);
                parent.unwrap_or("skill").to_owned()
            }
        }
    }
}

pub fn parse(identifier: &str) -> Result<Parsed> {
    let id = identifier.trim();
    let parsed = |source, kind| Parsed {
        source,
        kind,
        identifier: id.to_owned(),
    };
    if id.starts_with('/') || id.starts_with("./") || id.starts_with("../") || id.starts_with("~/")
    {
        let path = match id.strip_prefix("~/") {
            Some(rest) => std::env::home_dir()
                .context("no home directory")?
                .join(rest),
            None => PathBuf::from(id),
        };
        return Ok(parsed(Source::Local(path), "local"));
    }
    if id.contains("://") {
        let url = Url::parse(id).with_context(|| format!("not a URL: {id}"))?;
        if url.scheme() != "https" {
            bail!("only HTTPS URLs are fetched; refused {id}");
        }
        if !url.username().is_empty() || url.password().is_some() {
            bail!("a URL with credentials is refused");
        }
        if !url.path().ends_with("/SKILL.md") {
            bail!("a URL must point at a SKILL.md file (archives are not fetched): {id}");
        }
        return Ok(parsed(Source::Url(url), "url"));
    }
    if let Some(rest) = id.strip_prefix("official/") {
        let (path, reference) = split_ref(rest)?;
        let parts = segments(path, "official/<category>/<name>")?;
        if parts.len() != 2 {
            bail!("expected official/<category>/<name>, got {id}");
        }
        let commit = match reference {
            None => OFFICIAL_COMMIT.to_owned(),
            Some(r) if is_commit(r) => r.to_owned(),
            Some(r) => bail!("official/ takes a pinned commit (@ and 40 hex digits), not @{r}"),
        };
        let source = Source::GitHub {
            owner: OFFICIAL_OWNER.into(),
            repo: OFFICIAL_REPO.into(),
            path: format!("optional-skills/{}", parts.join("/")),
            reference: Some(commit),
        };
        return Ok(parsed(source, "official"));
    }
    if let Some(rest) = id.strip_prefix("skills-sh/") {
        let parts = segments(rest, "skills-sh/<owner>/<repo>/<skill>")?;
        if parts.len() != 3 {
            bail!("expected skills-sh/<owner>/<repo>/<skill>, got {id}");
        }
        let source = Source::SkillsSh {
            owner: parts[0].clone(),
            repo: parts[1].clone(),
            skill: parts[2].clone(),
        };
        return Ok(parsed(source, "skills-sh"));
    }
    let (path, reference) = split_ref(id)?;
    let parts = segments(path, "owner/repo/path")?;
    if parts.len() < 2 {
        bail!(
            "not an identifier: {id} (owner/repo/path, official/…, skills-sh/…, an https URL or a path)"
        );
    }
    let source = Source::GitHub {
        owner: parts[0].clone(),
        repo: parts[1].clone(),
        path: parts[2..].join("/"),
        reference: reference.map(str::to_owned),
    };
    Ok(parsed(source, "github"))
}

/// `a/b@ref` → (`a/b`, `ref`).
fn split_ref(text: &str) -> Result<(&str, Option<&str>)> {
    let Some((path, reference)) = text.rsplit_once('@') else {
        return Ok((text, None));
    };
    let fine = |c: char| c.is_ascii_alphanumeric() || "._-/".contains(c);
    if reference.is_empty() || !reference.chars().all(fine) || reference.contains("..") {
        bail!("not a git reference: @{reference}");
    }
    Ok((path, Some(reference)))
}

/// Path segments of letters, digits, `.`, `_`, `-` (no `.`/`..` alone).
fn segments(text: &str, shape: &str) -> Result<Vec<String>> {
    let fine = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let parts: Vec<String> = text.split('/').map(str::to_owned).collect();
    let bad = |p: &String| p.is_empty() || p == "." || p == ".." || !p.chars().all(fine);
    if parts.iter().any(bad) {
        bail!("expected {shape}, got {text:?}");
    }
    Ok(parts)
}

pub fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit())
}
