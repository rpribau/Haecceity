//! What a text of the team names (T101-001, T101-005): concepts of the vocabulary by their label or
//! an alias, cards and repositories by how people write them. Exact names only, compared on this
//! machine; no model and no guess.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use hae_forge::RepoSlug;
use hae_knowledge::Node;
use serde_json::Value;

/// `text` as phrases of words: `ErrorCode`, `error_code` and "Error codes" are all
/// `error code`; a name is not found across a full stop, a comma, a bracket or a line's end.
fn phrases(text: &str) -> Vec<Vec<String>> {
    let mut out = vec![Vec::new()];
    let chars: Vec<char> = text.chars().collect();
    let mut word = String::new();
    let end = |word: &mut String, out: &mut Vec<Vec<String>>| {
        if !word.is_empty() {
            let w = singular(&std::mem::take(word).to_lowercase());
            out.last_mut().expect("never empty").push(w);
        }
    };
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            end(&mut word, &mut out);
            if ".,;:!?\n()[]{}|\"".contains(c) {
                out.push(Vec::new());
            }
            continue;
        }
        let hump = c.is_uppercase()
            && i > 0
            && (chars[i - 1].is_lowercase()
                || (chars[i - 1].is_uppercase()
                    && chars.get(i + 1).is_some_and(|n| n.is_lowercase())
                    // `IDs`, `PRs`: a plural, not a new word
                    && !(chars[i + 1] == 's'
                        && chars.get(i + 2).is_none_or(|n| !n.is_alphanumeric()))));
        if hump {
            end(&mut word, &mut out);
        }
        word.push(c);
    }
    end(&mut word, &mut out);
    out
}

// shortcut: English plurals only, the same on both sides; a stemmer when a vocabulary needs one.
fn singular(word: &str) -> String {
    match word.strip_suffix("ies") {
        Some(stem) if stem.chars().count() > 1 => format!("{stem}y"),
        _ => match word.strip_suffix('s') {
            Some(stem) if stem.chars().count() > 1 && !stem.ends_with('s') => stem.to_owned(),
            _ => word.to_owned(),
        },
    }
}

/// The active concepts by every name they have.
pub(crate) struct Concepts {
    /// The words of a name → (concept key, the name as the lead wrote it).
    names: HashMap<Vec<String>, (String, String)>,
    longest: usize,
}

impl Concepts {
    pub(crate) fn of<'a>(concepts: impl Iterator<Item = &'a Node>) -> Self {
        let mut names = HashMap::new();
        for c in concepts.filter(|c| c.extra["status"] != "retired") {
            let slug = c.key.strip_prefix("concept:").unwrap_or(&c.key);
            let aliases =
                (c.extra["aliases"].as_array().into_iter().flatten()).filter_map(Value::as_str);
            for name in std::iter::once(c.label.as_str())
                .chain([slug])
                .chain(aliases)
            {
                let words = phrases(name).concat();
                // One letter names nothing.
                if words.iter().map(|w| w.chars().count()).sum::<usize>() > 1 {
                    (names.entry(words)).or_insert_with(|| (c.key.clone(), name.to_owned()));
                }
            }
        }
        let longest = names.keys().map(Vec::len).max().unwrap_or(0);
        Self { names, longest }
    }

    /// The concepts `text` names → the name it uses.
    pub(crate) fn named_in(&self, text: &str) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        if self.names.is_empty() {
            return out;
        }
        for words in phrases(text) {
            for at in 0..words.len() {
                for end in at + 1..=words.len().min(at + self.longest) {
                    if let Some((key, name)) = self.names.get(&words[at..end]) {
                        out.entry(key.clone()).or_insert_with(|| name.clone());
                    }
                }
            }
        }
        out
    }
}

/// The team's repositories, by the ways a directive names one.
pub(crate) struct Repositories {
    /// `owner/name` and `name`, lower-case → key; `None` when two repositories share it.
    names: HashMap<String, Option<String>>,
    hosts: BTreeSet<String>,
}

impl Repositories {
    pub(crate) fn of<'a>(keys: impl Iterator<Item = &'a str>) -> Self {
        let mut out = Self {
            names: HashMap::new(),
            hosts: BTreeSet::new(),
        };
        for key in keys {
            let Some(slug) = RepoSlug::parse(key) else {
                continue;
            };
            for name in [format!("{}/{}", slug.owner, slug.name), slug.name] {
                (out.names.entry(name.to_ascii_lowercase()))
                    .and_modify(|k| {
                        if k.as_deref() != Some(key) {
                            *k = None;
                        }
                    })
                    .or_insert_with(|| Some(key.to_owned()));
            }
            out.hosts.insert(slug.host);
        }
        out
    }

    fn key(&self, name: &str) -> Option<&String> {
        self.names.get(&name.to_ascii_lowercase())?.as_ref()
    }

    /// The cards (`owner/name#5`, `name#5`, a card's address) and the repositories (`owner/name`,
    /// `name`) that `text` names: key → the words that name it.
    pub(crate) fn named_in(&self, text: &str) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for host in &self.hosts {
            // no owner and no name: a bare `#5` says nothing here
            let slug = RepoSlug {
                host: host.clone(),
                owner: String::new(),
                name: String::new(),
            };
            for r in hae_forge::github::references(text, &slug) {
                let id = r.repository.strip_prefix("repo:").unwrap_or(&r.repository);
                let path = id.split_once('/').map_or(id, |(_, path)| path);
                if path == "/" {
                    continue;
                }
                let name = format!("{path}#{}", r.number);
                out.insert(super::team_links::card_key(&r), name);
            }
        }
        let part = |c: char| c.is_alphanumeric() || "-_./#".contains(c);
        for word in text.split(|c| !part(c)) {
            let word = word.trim_matches(['.', '/']);
            if let Some((repo, n)) = word.split_once('#') {
                if let (Some(key), Ok(n)) = (self.key(repo), n.parse::<u64>()) {
                    let id = key.strip_prefix("repo:").unwrap_or(key);
                    (out.entry(format!("card:{id}#{n}"))).or_insert_with(|| word.to_owned());
                }
            } else if let Some(key) = self.key(word) {
                out.entry(key.clone()).or_insert_with(|| word.to_owned());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t101_001_words_are_split_and_made_singular() {
        for name in [
            "ErrorCode",
            "error_code",
            "Error codes",
            "error-codes",
            "ERROR CODE",
        ] {
            assert_eq!(phrases(name).concat(), ["error", "code"], "{name}");
        }
        assert_eq!(phrases("currencies").concat(), ["currency"]);
        assert_eq!(
            phrases("the IDs of HTTPServer").concat(),
            ["the", "id", "of", "http", "server"]
        );
        assert_eq!(phrases("address status").concat(), ["address", "statu"]);
        assert_eq!(
            phrases("an error. Code it"),
            [vec!["an", "error"], vec!["code", "it"]]
        );
    }

    #[test]
    fn t101_005_a_text_names_cards_and_repositories() {
        let keys = [
            "repo:git.lab/hae/orders",
            "repo:git.lab/hae/stock",
            "repo:git.lab/x/stock",
        ];
        let found = Repositories::of(keys.into_iter()).named_in(
            "Change hae/orders#4 and orders#5 first (see http://git.lab/x/stock/issues/6), then \
             x/stock. The stock of preorders and pre-orders is #7.",
        );
        let found: Vec<(&str, &str)> = found.iter().map(|(k, v)| (&**k, &**v)).collect();
        assert_eq!(
            found,
            [
                ("card:git.lab/hae/orders#4", "hae/orders#4"),
                ("card:git.lab/hae/orders#5", "orders#5"),
                ("card:git.lab/x/stock#6", "x/stock#6"),
                ("repo:git.lab/x/stock", "x/stock"),
            ],
            "a short name two repositories share names neither"
        );
    }
}
