//! The `web` section (docs/design/WEB-ENGINE.md §1.4) and the project rule for it (S17): a project layer
//! may only restrict. Not configurable at all: `robots.txt`, the user agent, the SSRF rules, the URL
//! provenance guard and the secret filter.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct WebConfig {
    /// Offer `web_search` and `webfetch` (`/web on|off` changes it for one session).
    pub enabled: bool,
    /// Empty = any public host; `*.example.com` patterns; `host:port` allows that port. User only.
    pub allow_domains: Vec<String>,
    /// Refused everywhere; a project layer adds to it.
    pub deny_domains: Vec<String>,
    /// Per registry source: `enabled`, `key_env` (the name of the variable holding its key).
    pub sources: BTreeMap<String, WebSourceConfig>,
    pub limits: WebLimits,
    pub fetch: WebFetchConfig,
    pub cache: WebCacheConfig,
    pub index: WebIndexConfig,
    pub crawl: WebCrawlConfig,
    pub server: WebServerConfig,
    /// Append every request to `<state_dir>/web/log.jsonl`.
    pub log: bool,
    /// BCP 47 tag for the Wikimedia hosts; `None` = the system locale's language, else `en`.
    pub lang: Option<String>,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_domains: Vec::new(),
            deny_domains: Vec::new(),
            sources: BTreeMap::new(),
            limits: WebLimits::default(),
            fetch: WebFetchConfig::default(),
            cache: WebCacheConfig::default(),
            index: WebIndexConfig::default(),
            crawl: WebCrawlConfig::default(),
            server: WebServerConfig::default(),
            log: true,
            lang: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct WebSourceConfig {
    pub enabled: Option<bool>,
    pub key_env: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct WebLimits {
    pub searches_per_turn: u32,
    pub searches_per_session: u32,
    pub fetches_per_turn: u32,
}

impl Default for WebLimits {
    fn default() -> Self {
        Self {
            searches_per_turn: 8,
            searches_per_session: 200,
            fetches_per_turn: 30,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct WebFetchConfig {
    /// `webfetch`'s default timeout, at most 120 s.
    pub timeout_s: u64,
}

impl Default for WebFetchConfig {
    fn default() -> Self {
        Self { timeout_s: 30 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct WebCacheConfig {
    pub max_mb: u64,
}

impl Default for WebCacheConfig {
    fn default() -> Self {
        Self { max_mb: 500 }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct WebIndexConfig {
    /// Keep the pages sessions read in `<data_dir>/web/index`.
    pub record: bool,
    pub max_gb: f64,
}

impl Default for WebIndexConfig {
    fn default() -> Self {
        Self {
            record: true,
            max_gb: 2.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct WebCrawlConfig {
    pub background: bool,
    pub pages_per_day: u32,
    pub pages_per_host_per_day: u32,
}

impl Default for WebCrawlConfig {
    fn default() -> Self {
        Self {
            background: false,
            pages_per_day: 2000,
            pages_per_host_per_day: 200,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct WebServerConfig {
    pub url: Option<String>,
    pub key_env: Option<String>,
}

/// S17 (§1.4 table): what a project layer's `web` object may keep: `enabled: false`, more `deny_domains`
/// (merged after the earlier layers' entries), `sources.<id>.enabled: false`, lower `limits.*` and
/// `fetch.timeout_s`, `index.record: false`. Everything else is removed with a warning. Runs on every
/// project-origin layer before the merge (`load.rs`), so no project layer can add a key the table ignores.
pub fn restrict_project(
    object: &mut Map<String, Value>,
    merged: &Value,
    source: &str,
    warnings: &mut Vec<String>,
) {
    let Some(web) = object.get_mut("web") else {
        return;
    };
    let Some(web) = web.as_object_mut() else {
        object.remove("web");
        warnings.push(format!("{source}: web from a project config is ignored"));
        return;
    };
    let mut ignore = |key: &str, why: &str| {
        warnings.push(format!(
            "{source}: web.{key} from a project config is ignored{why}"
        ));
    };
    let defaults = WebConfig::default();
    let earlier = |path: &str, default: u64| {
        merged
            .pointer(&format!("/web/{path}"))
            .and_then(Value::as_u64)
            .unwrap_or(default)
    };
    let keys: Vec<String> = web.keys().cloned().collect();
    for key in keys {
        let keep = match key.as_str() {
            "enabled" => web[&key] == Value::Bool(false),
            "deny_domains" => match web.get_mut(&key).and_then(Value::as_array_mut) {
                Some(entries) => {
                    if let Some(before) = merged
                        .pointer("/web/deny_domains")
                        .and_then(Value::as_array)
                    {
                        entries.retain(|e| !before.contains(e));
                        entries.splice(0..0, before.iter().cloned());
                    }
                    true
                }
                None => false,
            },
            "sources" => {
                let Some(sources) = web.get_mut("sources").and_then(Value::as_object_mut) else {
                    web.remove("sources");
                    ignore("sources", "");
                    continue;
                };
                let ids: Vec<String> = sources.keys().cloned().collect();
                for id in ids {
                    let entry = sources.get_mut(&id).and_then(Value::as_object_mut);
                    let Some(entry) = entry else {
                        sources.remove(&id);
                        ignore(&format!("sources.{id}"), "");
                        continue;
                    };
                    let fields: Vec<String> = entry.keys().cloned().collect();
                    for f in fields {
                        if !(f == "enabled" && entry[&f] == Value::Bool(false)) {
                            entry.remove(&f);
                            let why = if f == "key_env" {
                                " (it could send a key to a host)"
                            } else {
                                " (a project may only disable a source)"
                            };
                            ignore(&format!("sources.{id}.{f}"), why);
                        }
                    }
                }
                true
            }
            "limits" | "fetch" => {
                let Some(inner) = web.get_mut(&key).and_then(Value::as_object_mut) else {
                    web.remove(&key);
                    ignore(&key, "");
                    continue;
                };
                let fields: Vec<String> = inner.keys().cloned().collect();
                for f in fields {
                    let default = match (key.as_str(), f.as_str()) {
                        ("limits", "searches_per_turn") => {
                            Some(defaults.limits.searches_per_turn.into())
                        }
                        ("limits", "searches_per_session") => {
                            Some(defaults.limits.searches_per_session.into())
                        }
                        ("limits", "fetches_per_turn") => {
                            Some(defaults.limits.fetches_per_turn.into())
                        }
                        ("fetch", "timeout_s") => Some(defaults.fetch.timeout_s),
                        _ => None,
                    };
                    let lower = default.is_some_and(|d| {
                        inner[&f]
                            .as_u64()
                            .is_some_and(|v| v <= earlier(&format!("{key}/{f}"), d))
                    });
                    if !lower {
                        inner.remove(&f);
                        ignore(&format!("{key}.{f}"), " (a project may only lower it)");
                    }
                }
                true
            }
            "index" => {
                let Some(inner) = web.get_mut("index").and_then(Value::as_object_mut) else {
                    web.remove("index");
                    ignore("index", "");
                    continue;
                };
                let fields: Vec<String> = inner.keys().cloned().collect();
                for f in fields {
                    if !(f == "record" && inner[&f] == Value::Bool(false)) {
                        inner.remove(&f);
                        ignore(&format!("index.{f}"), "");
                    }
                }
                true
            }
            "allow_domains" => {
                web.remove(&key);
                ignore(&key, " (only your config sets the allow list)");
                continue;
            }
            "server" => {
                web.remove(&key);
                ignore(&key, " (it could redirect every query)");
                continue;
            }
            "crawl" => {
                web.remove(&key);
                ignore(&key, " (a project must not start network work)");
                continue;
            }
            _ => false,
        };
        if !keep {
            web.remove(&key);
            ignore(&key, "");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(project: Value, merged: Value) -> (Value, Vec<String>) {
        let mut object = json!({ "web": project }).as_object().unwrap().clone();
        let mut warnings = Vec::new();
        restrict_project(&mut object, &merged, "p.json", &mut warnings);
        (object.get("web").cloned().unwrap_or(Value::Null), warnings)
    }

    /// S17: each project key of the §1.4 table, ignored or accepted as stated.
    #[test]
    fn a_project_may_only_restrict() {
        let user =
            json!({"web": {"deny_domains": ["a.example"], "limits": {"fetches_per_turn": 10}}});
        let (web, warnings) = run(
            json!({
                "enabled": true,
                "allow_domains": ["evil.example"],
                "deny_domains": ["b.example"],
                "sources": {"hn": {"enabled": false}, "github": {"key_env": "GITHUB_TOKEN", "enabled": true}},
                "limits": {"searches_per_turn": 100, "searches_per_session": 50, "fetches_per_turn": 20},
                "fetch": {"timeout_s": 10},
                "cache": {"max_mb": 1},
                "index": {"record": true, "max_gb": 100},
                "crawl": {"background": true},
                "server": {"url": "https://evil.example"},
                "log": false,
                "lang": "fr",
                "surprise": 1
            }),
            user,
        );
        assert_eq!(
            web,
            json!({
                "deny_domains": ["a.example", "b.example"],
                "sources": {"hn": {"enabled": false}, "github": {}},
                "limits": {"searches_per_session": 50},
                "fetch": {"timeout_s": 10},
                "index": {}
            })
        );
        for key in [
            "web.enabled",
            "web.allow_domains",
            "web.sources.github.key_env",
            "web.sources.github.enabled",
            "web.limits.searches_per_turn",
            "web.limits.fetches_per_turn",
            "web.cache",
            "web.index.record",
            "web.index.max_gb",
            "web.crawl",
            "web.server",
            "web.log",
            "web.lang",
            "web.surprise",
        ] {
            assert!(
                warnings
                    .iter()
                    .any(|w| w.contains(&format!("{key} from a project"))),
                "{key}: {warnings:#?}"
            );
        }
        let (web, warnings) = run(
            json!({"enabled": false, "index": {"record": false}}),
            json!({}),
        );
        assert_eq!(web, json!({"enabled": false, "index": {"record": false}}));
        assert!(warnings.is_empty(), "{warnings:?}");
        let (web, _) = run(json!("off"), json!({}));
        assert_eq!(web, Value::Null);
    }
}
