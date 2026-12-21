//! The network side, used only by a command the user typed. Rules: HTTPS only; every host is
//! named on stderr before its first request; a host that resolves to a private, loopback or
//! link-local address is refused, and the connection is pinned to the addresses checked; a
//! redirect is followed only to the same host over HTTPS, otherwise the command stops and says
//! where it pointed; every body is read with a cap; no credential header is ever sent (no
//! provider key, no `GITHUB_TOKEN`), only `User-Agent` and `Accept`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::{Client, Url, header};
use serde_json::Value;

use crate::bundle::{self, Bundle, Entry, File, MAX_FILE, MAX_FILES, MAX_TOTAL};
use crate::source::{Source, is_commit};

/// An API answer (a repository tree) at most.
const MAX_JSON: u64 = 16 << 20;
const MAX_REDIRECTS: usize = 3;

pub struct Fetcher {
    api: Url,
    raw: Url,
    /// Tests only: plain HTTP and loopback addresses (the mock server).
    insecure: bool,
    clients: Mutex<HashMap<String, Client>>,
    say: Box<dyn Fn(&str) + Send + Sync>,
}

/// What a source delivered.
pub struct Fetched {
    pub bundle: Bundle,
    /// `github:owner/repo@<commit>/path`, the URL, or the canonical local path.
    pub resolved: String,
    pub commit: Option<String>,
}

impl Fetcher {
    /// The real endpoints; `say` receives the `contacting <host>` lines.
    pub fn new(say: Box<dyn Fn(&str) + Send + Sync>) -> Self {
        Self {
            api: Url::parse("https://api.github.com/").expect("static URL"),
            raw: Url::parse("https://raw.githubusercontent.com/").expect("static URL"),
            insecure: false,
            clients: Mutex::default(),
            say,
        }
    }

    #[cfg(test)]
    pub(crate) fn for_tests(base: &str, say: Box<dyn Fn(&str) + Send + Sync>) -> Self {
        Self {
            api: Url::parse(&format!("{base}/api/")).unwrap(),
            raw: Url::parse(&format!("{base}/raw/")).unwrap(),
            insecure: true,
            clients: Mutex::default(),
            say,
        }
    }

    /// The bundle of `source` (no file is written).
    pub async fn fetch(&self, source: &Source) -> Result<Fetched> {
        match source {
            Source::Local(path) => {
                let dir = path
                    .canonicalize()
                    .with_context(|| format!("cannot read {}", path.display()))?;
                Ok(Fetched {
                    bundle: bundle::read_dir(&dir)?,
                    resolved: dir.display().to_string(),
                    commit: None,
                })
            }
            Source::Url(url) => {
                let bytes = self.get(url.clone(), MAX_FILE).await?;
                let mut bundle = Bundle::default();
                bundle.push(File {
                    path: "SKILL.md".into(),
                    bytes,
                    executable: false,
                })?;
                Ok(Fetched {
                    bundle,
                    resolved: url.to_string(),
                    commit: None,
                })
            }
            Source::GitHub {
                owner,
                repo,
                path,
                reference,
            } => {
                let commit = self.commit(owner, repo, reference.as_deref()).await?;
                let tree = self.folder_tree(owner, repo, &commit, path).await?;
                self.download_tree(owner, repo, &commit, path, &tree).await
            }
            Source::SkillsSh { owner, repo, skill } => {
                let commit = self.commit(owner, repo, None).await?;
                let tree = self.tree(owner, repo, &commit).await?;
                let path = skills_sh_path(&tree, skill)?;
                self.download_tree(owner, repo, &commit, &path, &tree).await
            }
        }
    }

    /// `official/<category>/<name>` of every skill in the official folder at `commit`.
    pub async fn official_index(&self, commit: &str) -> Result<Vec<String>> {
        use crate::source::{OFFICIAL_OWNER, OFFICIAL_REPO};
        let tree = self
            .folder_tree(OFFICIAL_OWNER, OFFICIAL_REPO, commit, "optional-skills")
            .await?;
        let mut names: Vec<String> = blobs(&tree)
            .filter_map(|(path, _)| {
                let rest = path.strip_prefix("optional-skills/")?;
                let folder = rest.strip_suffix("/SKILL.md")?;
                (folder.split('/').count() == 2).then(|| format!("official/{folder}"))
            })
            .collect();
        names.sort();
        Ok(names)
    }

    async fn commit(&self, owner: &str, repo: &str, reference: Option<&str>) -> Result<String> {
        let reference = match reference {
            Some(r) if is_commit(r) => return Ok(r.to_ascii_lowercase()),
            Some(r) => r.to_owned(),
            None => {
                let info = self.json(&[repo_path(owner, repo)]).await?;
                info["default_branch"]
                    .as_str()
                    .context("the repository has no default branch")?
                    .to_owned()
            }
        };
        let mut segments = repo_path(owner, repo);
        segments.extend(["commits".to_owned(), reference.clone()]);
        let commit = self.json(&[segments]).await?;
        match commit["sha"].as_str() {
            Some(sha) if is_commit(sha) => Ok(sha.to_ascii_lowercase()),
            _ => bail!("{owner}/{repo}: no commit for {reference}"),
        }
    }

    async fn tree(&self, owner: &str, repo: &str, commit: &str) -> Result<Value> {
        let mut segments = repo_path(owner, repo);
        segments.extend(["git".into(), "trees".into(), commit.to_owned()]);
        let mut url = join(&self.api, &segments);
        url.set_query(Some("recursive=1"));
        let tree: Value = serde_json::from_slice(&self.get(url, MAX_JSON).await?)
            .context("GitHub answered with something that is not JSON")?;
        if tree["truncated"] == Value::Bool(true) {
            bail!("{owner}/{repo}: the repository tree is too large to list");
        }
        Ok(tree)
    }

    /// The tree of the folder `path` at `commit`, paths relative to the repository. The
    /// parent folder's listing gives the folder's tree id, so a large repository is never
    /// listed whole.
    async fn folder_tree(
        &self,
        owner: &str,
        repo: &str,
        commit: &str,
        path: &str,
    ) -> Result<Value> {
        if path.is_empty() {
            return self.tree(owner, repo, commit).await;
        }
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        let mut segments = repo_path(owner, repo);
        segments.push("contents".into());
        segments.extend(
            parent
                .split('/')
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        );
        let mut url = join(&self.api, &segments);
        url.set_query(Some(&format!("ref={commit}")));
        let listing: Value = serde_json::from_slice(&self.get(url, MAX_JSON).await?)
            .context("GitHub answered with something that is not JSON")?;
        let sha = listing
            .as_array()
            .into_iter()
            .flatten()
            .find(|e| e["name"] == name && e["type"] == "dir")
            .and_then(|e| e["sha"].as_str())
            .filter(|sha| is_commit(sha))
            .with_context(|| format!("{owner}/{repo}@{commit}: no folder {path}"))?;
        let mut tree = self.tree(owner, repo, sha).await?;
        for entry in tree["tree"].as_array_mut().into_iter().flatten() {
            if let Some(rel) = entry["path"].as_str() {
                entry["path"] = Value::String(format!("{path}/{rel}"));
            }
        }
        Ok(tree)
    }

    /// Checks every entry under `path`, then downloads the kept files.
    async fn download_tree(
        &self,
        owner: &str,
        repo: &str,
        commit: &str,
        path: &str,
        tree: &Value,
    ) -> Result<Fetched> {
        let prefix = if path.is_empty() {
            String::new()
        } else {
            format!("{path}/")
        };
        let mut bundle = Bundle::default();
        let mut wanted: Vec<(String, u64, bool)> = Vec::new();
        for entry in tree["tree"].as_array().into_iter().flatten() {
            let full = entry["path"].as_str().unwrap_or_default();
            let Some(rel) = full.strip_prefix(&prefix) else {
                continue;
            };
            let verdict = bundle::check_path(rel)?;
            let mode = entry["mode"].as_str().unwrap_or_default();
            match entry["type"].as_str() {
                Some("tree") => continue,
                Some("blob") if mode == "120000" => bail!("{rel:?} is a symbolic link; refused"),
                Some("blob") => {}
                Some("commit") => bail!("{rel:?} is a git submodule; refused"),
                other => bail!("{rel:?} has an unknown entry type {other:?}; refused"),
            }
            if let Entry::Skip(why) = verdict {
                bundle.skip(rel, why);
                continue;
            }
            let size = entry["size"].as_u64().context("a tree entry has no size")?;
            wanted.push((rel.to_owned(), size, mode == "100755"));
        }
        if !wanted.iter().any(|(rel, ..)| rel == "SKILL.md") {
            bail!("{owner}/{repo}@{commit}: no SKILL.md in {path:?}");
        }
        // The caps are checked on the tree's sizes first, so nothing large is downloaded.
        if wanted.len() > MAX_FILES {
            bail!("more than {MAX_FILES} files in the skill; refused");
        }
        if let Some((rel, ..)) = wanted.iter().find(|(_, size, _)| *size > MAX_FILE) {
            bail!("{rel:?} is over {} KiB; refused", MAX_FILE >> 10);
        }
        if wanted.iter().map(|(_, size, _)| size).sum::<u64>() > MAX_TOTAL {
            bail!("the skill is over {} MiB; refused", MAX_TOTAL >> 20);
        }
        for (rel, size, executable) in wanted {
            let mut segments = vec![owner.to_owned(), repo.to_owned(), commit.to_owned()];
            segments.extend(format!("{prefix}{rel}").split('/').map(str::to_owned));
            let bytes = self.get(join(&self.raw, &segments), MAX_FILE).await?;
            if bytes.len() as u64 != size {
                bail!(
                    "{rel:?}: {} bytes downloaded, the tree says {size}",
                    bytes.len()
                );
            }
            bundle.push(File {
                path: rel,
                bytes,
                executable,
            })?;
        }
        Ok(Fetched {
            bundle,
            resolved: format!("github:{owner}/{repo}@{commit}/{path}"),
            commit: Some(commit.to_owned()),
        })
    }

    async fn json(&self, segments: &[Vec<String>]) -> Result<Value> {
        let url = join(&self.api, &segments.concat());
        serde_json::from_slice(&self.get(url, MAX_JSON).await?)
            .context("GitHub answered with something that is not JSON")
    }

    /// One GET with the rules of this module; the body at most `cap` bytes.
    pub async fn get(&self, mut url: Url, cap: u64) -> Result<Vec<u8>> {
        for _ in 0..=MAX_REDIRECTS {
            if url.scheme() != "https" && !self.insecure {
                bail!("{url}: only HTTPS is fetched; refused");
            }
            let client = self.client(&url).await?;
            let mut response = client
                .get(url.clone())
                .header(header::ACCEPT, "application/vnd.github+json, */*")
                .send()
                .await
                .with_context(|| format!("cannot fetch {url}"))?;
            let status = response.status();
            if status.is_redirection() {
                let location = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|l| l.to_str().ok())
                    .with_context(|| format!("{url}: a redirect without a location"))?;
                let next = url.join(location)?;
                if next.host_str() != url.host_str()
                    || next.port_or_known_default() != url.port_or_known_default()
                    || next.scheme() != url.scheme()
                {
                    bail!("{url} redirects to {next}, another host; not followed");
                }
                url = next;
                continue;
            }
            if !status.is_success() {
                bail!("{url}: HTTP {status}");
            }
            if response.content_length().is_some_and(|n| n > cap) {
                bail!("{url}: over {cap} bytes; refused");
            }
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                if (body.len() + chunk.len()) as u64 > cap {
                    bail!("{url}: over {cap} bytes; refused");
                }
                body.extend_from_slice(&chunk);
            }
            return Ok(body);
        }
        bail!("{url}: more than {MAX_REDIRECTS} redirects");
    }

    /// One client per host, pinned to the addresses that passed the check.
    async fn client(&self, url: &Url) -> Result<Client> {
        let host = url.host_str().context("a URL without a host")?.to_owned();
        let port = url.port_or_known_default().unwrap_or(443);
        let key = format!("{host}:{port}");
        if let Some(client) = self
            .clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return Ok(client.clone());
        }
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        let addrs: Vec<SocketAddr> = tokio::net::lookup_host((bare, port))
            .await
            .with_context(|| format!("cannot resolve {host}"))?
            .collect();
        if addrs.is_empty() {
            bail!("cannot resolve {host}");
        }
        if !self.insecure
            && let Some(addr) = addrs.iter().find(|a| private(a.ip()))
        {
            bail!(
                "{host} resolves to {}, a private address; refused",
                addr.ip()
            );
        }
        (self.say)(&format!("contacting {host}"));
        let builder = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .https_only(!self.insecure)
            // A proxy would resolve the name itself and undo the address check (WE1).
            .no_proxy()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .user_agent(hae_net::identity::user_agent(hae_net::Role::Fetch))
            .resolve_to_addrs(bare, &addrs);
        let client = hae_provider::build_client(builder).map_err(anyhow::Error::msg)?;
        self.clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, client.clone());
        Ok(client)
    }
}

fn repo_path(owner: &str, repo: &str) -> Vec<String> {
    vec!["repos".into(), owner.into(), repo.into()]
}

/// `base` + percent-encoded `segments`.
fn join(base: &Url, segments: &[String]) -> Url {
    let mut url = base.clone();
    {
        let mut path = url.path_segments_mut().expect("http URLs have paths");
        path.pop_if_empty();
        path.extend(segments);
    }
    url
}

fn blobs(tree: &Value) -> impl Iterator<Item = (&str, &Value)> {
    tree["tree"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["type"] == "blob")
        .filter_map(|e| Some((e["path"].as_str()?, e)))
}

/// The folder of the one `SKILL.md` whose folder is named `skill`.
fn skills_sh_path(tree: &Value, skill: &str) -> Result<String> {
    let found: Vec<&str> = blobs(tree)
        .filter_map(|(path, _)| {
            let folder = path.strip_suffix("/SKILL.md")?;
            (folder.rsplit('/').next() == Some(skill)).then_some(folder)
        })
        .collect();
    match found.as_slice() {
        [one] => Ok((*one).to_owned()),
        [] => bail!("no skill named {skill} in the repository"),
        many => bail!(
            "{} skills named {skill} in the repository: {}",
            many.len(),
            many.join(", ")
        ),
    }
}

/// Addresses a fetch must never reach: the IANA special-purpose ranges of the web engine's one rule
/// (`hae_net::ssrf`, WEB-ENGINE.md §3.1), so skills and the web engine refuse the same addresses.
pub use hae_net::ssrf::private;
