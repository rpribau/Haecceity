//! What a file says of another project (T97-002): a Python import that is neither the project's
//! nor declared, and the repositories a document names. They are kept with the names the store
//! still has to resolve (`symbol_refs`), under a prefix with a space, so none is ever taken for a
//! symbol; [`crate::query::me_view`] matches them against the person's other projects.

use std::collections::BTreeSet;

pub(crate) const IMPORT: &str = "import ";
pub(crate) const REPOSITORY: &str = "repository ";

/// At most this many repositories are kept per document.
const REPOSITORIES_MAX: usize = 200;

/// `from <module> import <name>` (`*`: all of it, or `import <module>`).
pub(crate) fn import(module: &str, name: &str) -> String {
    format!("{IMPORT}{module} {name}")
}

/// The repositories `text` may name: `owner/name` (alone, with `#n`), and an address or a git
/// remote as `host/owner/name`; in lower case, as a forge reads them. A path of two folders looks
/// the same, so a name counts only when a project has it.
pub(crate) fn repositories(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    let whole = |s: &str| !s.is_empty() && !s.starts_with('.') && s.chars().all(part);
    for word in text.split(|c: char| !(part(c) || matches!(c, '/' | ':' | '@'))) {
        let word = word.trim_end_matches(['.', ':', '/']);
        let word = word.strip_suffix(".git").unwrap_or(word);
        // `https://host:3000/owner/name/…`, `git@host:owner/name`
        let named = if let Some((_, rest)) = word.split_once("://") {
            let mut parts = rest.split('/');
            let host = parts.next().unwrap_or_default();
            let host = host.rsplit('@').next().unwrap_or_default();
            let host = host.split(':').next().unwrap_or_default();
            [
                host,
                parts.next().unwrap_or_default(),
                parts.next().unwrap_or_default(),
            ]
            .join("/")
        } else if let Some((_, rest)) = word.split_once('@') {
            rest.replacen(':', "/", 1)
        } else {
            word.to_owned()
        };
        let parts: Vec<&str> = named.split('/').collect();
        let wanted = if word.contains(['@', ':']) { 3 } else { 2 };
        if parts.len() == wanted && parts.iter().all(|p| whole(p)) {
            out.insert(format!("{REPOSITORY}{}", named.to_ascii_lowercase()));
        }
        if out.len() >= REPOSITORIES_MAX {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_repositories_a_text_names() {
        let text = "Bodies follow `hae-lab/contracts` (hae-lab/Inventory#2, see docs/api.md, \
                    a/b/c and and/or).\n\ngit clone https://git.lab:3000/hae-lab/orders.git\n\
                    git@github.com:acme/web.git https://git.lab/x/y/issues/3";
        let got: Vec<String> = (repositories(text).into_iter())
            .map(|r| r[REPOSITORY.len()..].to_owned())
            .collect();
        assert_eq!(
            got,
            [
                "and/or",
                "docs/api.md",
                "git.lab/hae-lab/orders",
                "git.lab/x/y",
                "github.com/acme/web",
                "hae-lab/contracts",
                "hae-lab/inventory"
            ]
        );
    }
}
