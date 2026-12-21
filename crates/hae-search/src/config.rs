//! `search.toml` (§3.13 "Config"): the operator's keys (SHA-256 hashes, never the keys), crawl budgets, contact,
//! seeds and domain lists. Unknown keys are errors: a typo in a security file must not silently mean "no limit".
//!
//! ```toml
//! operator_contact = "mailto:ops@example.org"
//! allow_domains = []                 # empty = any public host
//! deny_domains = ["private.example.org"]
//! seeds = ["https://docs.example.org/", "blog.example.org"]
//!
//! [crawl]                            # defaults: 10 × the client's (§1.4)
//! pages_per_day = 20000
//! pages_per_host_per_day = 2000
//!
//! [[keys]]
//! name = "laptop"
//! sha256 = "<64 hex characters: printf %s \"$KEY\" | shasum -a 256>"
//! per_minute = 60                    # requests a minute (default 60)
//! seed = false                       # may POST /v1/seed (an operator key)
//! ```

use std::path::Path;

use anyhow::{Context, bail};
use hae_index::CrawlConfig;
use toml_edit::{DocumentMut, Item, Value};

use crate::keys::Key;

#[derive(Debug, Clone)]
pub struct Config {
    pub keys: Vec<Key>,
    pub crawl: CrawlConfig,
    pub operator_contact: Option<String>,
    /// Hosts or URLs the operator typed; checked like `POST /v1/seed` at every start.
    pub seeds: Vec<String>,
    pub allow_domains: Vec<String>,
    pub deny_domains: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        let c = CrawlConfig::default();
        Config {
            keys: Vec::new(),
            crawl: CrawlConfig {
                pages_per_day: c.pages_per_day * 10,
                pages_per_host_per_day: c.pages_per_host_per_day * 10,
            },
            operator_contact: None,
            seeds: Vec::new(),
            allow_domains: Vec::new(),
            deny_domains: Vec::new(),
        }
    }
}

const PER_MINUTE: u32 = 60;
const MAX_PER_MINUTE: i64 = 6_000;

impl Config {
    pub fn load(path: &Path) -> anyhow::Result<Config> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Config::parse(&text).with_context(|| format!("in {}", path.display()))
    }

    pub fn parse(text: &str) -> anyhow::Result<Config> {
        let doc: DocumentMut = text.parse()?;
        let mut cfg = Config::default();
        for (k, item) in doc.iter() {
            match k {
                "operator_contact" => cfg.operator_contact = Some(string(k, item)?),
                "seeds" => cfg.seeds = strings(k, item)?,
                "allow_domains" => cfg.allow_domains = strings(k, item)?,
                "deny_domains" => cfg.deny_domains = strings(k, item)?,
                "crawl" => {
                    let t = item.as_table_like().context("crawl must be a table")?;
                    for (ck, ci) in t.iter() {
                        let n = u32::try_from(int(ck, ci)?)
                            .ok()
                            .filter(|n| *n > 0)
                            .with_context(|| format!("crawl.{ck} must be a positive number"))?;
                        match ck {
                            "pages_per_day" => cfg.crawl.pages_per_day = n,
                            "pages_per_host_per_day" => cfg.crawl.pages_per_host_per_day = n,
                            _ => bail!("unknown key crawl.{ck}"),
                        }
                    }
                }
                "keys" => {
                    let a = item
                        .as_array_of_tables()
                        .context("keys must be [[keys]] tables")?;
                    for t in a.iter() {
                        let key = self::key(t)?;
                        if cfg.keys.iter().any(|o| o.name == key.name) {
                            bail!("two keys are named {:?}", key.name);
                        }
                        cfg.keys.push(key);
                    }
                }
                _ => bail!("unknown key {k}"),
            }
        }
        Ok(cfg)
    }
}

fn key(t: &toml_edit::Table) -> anyhow::Result<Key> {
    let (mut name, mut hash, mut per_minute, mut seed) = (None, None, PER_MINUTE, false);
    for (k, item) in t.iter() {
        match k {
            "name" => name = Some(string(k, item)?),
            "sha256" => hash = Some(string(k, item)?),
            "per_minute" => {
                per_minute = u32::try_from(int(k, item)?)
                    .ok()
                    .filter(|n| (1..=MAX_PER_MINUTE as u32).contains(n))
                    .with_context(|| {
                        format!("keys.per_minute must be between 1 and {MAX_PER_MINUTE}")
                    })?;
            }
            "seed" => {
                seed = item.as_bool().context("keys.seed must be true or false")?;
            }
            _ => bail!("unknown key keys.{k}"),
        }
    }
    let name = name
        .filter(|n| !n.trim().is_empty() && n.len() <= 64 && !n.chars().any(char::is_control))
        .context("every key needs a name (1-64 printable characters)")?;
    let hash = hash.with_context(|| format!("key {name:?} needs sha256"))?;
    Key::new(name, &hash, per_minute, seed)
}

fn value<'a>(k: &str, item: &'a Item) -> anyhow::Result<&'a Value> {
    item.as_value()
        .with_context(|| format!("{k} must be a value"))
}

fn string(k: &str, item: &Item) -> anyhow::Result<String> {
    Ok(value(k, item)?
        .as_str()
        .with_context(|| format!("{k} must be a string"))?
        .to_string())
}

fn int(k: &str, item: &Item) -> anyhow::Result<i64> {
    value(k, item)?
        .as_integer()
        .with_context(|| format!("{k} must be a number"))
}

fn strings(k: &str, item: &Item) -> anyhow::Result<Vec<String>> {
    value(k, item)?
        .as_array()
        .with_context(|| format!("{k} must be a list of strings"))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .with_context(|| format!("{k} must be a list of strings"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    #[test]
    fn full_file() {
        let c = Config::parse(&format!(
            "operator_contact = \"mailto:ops@example.org\"\nseeds = [\"docs.rs\"]\ndeny_domains = [\"x.example.org\"]\n\
             [crawl]\npages_per_day = 5\n[[keys]]\nname = \"a\"\nsha256 = \"{HASH}\"\nper_minute = 2\nseed = true\n\
             [[keys]]\nname = \"b\"\nsha256 = \"{}\"\n",
            HASH.to_uppercase()
        ))
        .unwrap();
        assert_eq!(c.keys.len(), 2);
        assert_eq!((c.keys[0].per_minute, c.keys[0].seed), (2, true));
        assert_eq!((c.keys[1].per_minute, c.keys[1].seed), (60, false));
        assert_eq!(c.crawl.pages_per_day, 5);
        assert_eq!(c.crawl.pages_per_host_per_day, 2_000);
        assert_eq!(c.seeds, ["docs.rs"]);
        assert_eq!(Config::default().crawl.pages_per_day, 20_000);
    }

    #[test]
    fn mistakes_are_errors() {
        for bad in [
            "keyz = []",
            "[crawl]\npages_per_dya = 1",
            "[crawl]\npages_per_day = 0",
            "[[keys]]\nname = \"a\"",
            "[[keys]]\nsha256 = \"00\"",
            &format!("[[keys]]\nname = \"a\"\nsha256 = \"{}\"", &HASH[1..]),
            &format!("[[keys]]\nname = \"a\"\nsha256 = \"{HASH}\"\nper_minute = 0"),
            &format!("[[keys]]\nname = \"a\"\nsha256 = \"{HASH}\"\nrate = 1"),
            &format!(
                "[[keys]]\nname = \"a\"\nsha256 = \"{HASH}\"\n[[keys]]\nname = \"a\"\nsha256 = \"{HASH}\""
            ),
            "seeds = \"docs.rs\"",
        ] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
    }
}
