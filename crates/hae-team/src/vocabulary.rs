//! The shared vocabulary: `team/ontology/vocabulary.json` (+ `.sig`), signed by a lead, and the
//! proposals under `team/ontology/proposals/` (docs/design/KNOWLEDGE-CORE-2.md §8.2). Types: TK0,
//! FROZEN; the verbs as file edits and the compatibility rule: TK2.
//!
//! Compatibility: a reader with an older verified version applies what it understands and keeps
//! unknown fields (`other`); a rename or merge always leaves an alias; a concept is never deleted,
//! only retired.

use serde::{Deserialize, Serialize};

pub const VOCABULARY_FILE: &str = "team/ontology/vocabulary.json";
pub const PROPOSALS_DIR: &str = "team/ontology/proposals";
/// A concept's `label` (characters).
pub const LABEL_MAX: usize = 60;
/// A concept's `definition` (characters).
pub const DEFINITION_MAX: usize = 300;
pub const ALIASES_MAX: usize = 20;
/// Concepts in one vocabulary.
pub const CONCEPTS_MAX: usize = 2_000;
/// A slug: lower-case ASCII letters, digits and `-`, at most this long.
pub const SLUG_MAX: usize = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vocabulary {
    /// [`crate::FILE_VERSION`].
    pub v: u32,
    /// Bumped on every change; readers keep the highest they have verified.
    pub version: u64,
    pub concepts: Vec<Concept>,
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Concept {
    pub slug: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    pub status: ConceptStatus,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub aliases: Vec<String>,
    /// `YYYY-MM-DD`.
    pub since: String,
    /// `acct:<host>/<login>` of the lead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// The slug a retired concept was merged into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<String>,
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConceptStatus {
    Active,
    Retired,
}

/// `team/ontology/proposals/<id>.json`: a proposed concept or change, by anyone (§8.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConceptProposal {
    pub v: u32,
    /// UUID v7.
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// `acct:<host>/<login>`.
    pub author: String,
    /// RFC 3339.
    pub created: String,
    /// The model topic it comes from (`topic:<slug>`), for `approve <topic>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
}

impl ConceptProposal {
    /// SHA-256 (hex) of what a proposal's row shows: its label, author, definition and topic.
    /// The page sends it back with Approve (`/ontology accept <id> <hash>`), and a proposal
    /// that is not the one the row drew is refused (T44-013).
    pub fn row_hash(&self) -> String {
        use sha2::{Digest, Sha256};
        let shown = serde_json::json!([self.label, self.author, self.definition, self.topic]);
        let digest = Sha256::digest(shown.to_string().as_bytes());
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// The §8.2 verbs, run through [`crate::run_verb`]. All but `Propose` are a lead's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OntologyVerb {
    /// A `Concept` from a model `Topic` (key `topic:<slug>` or a normalised label members'
    /// packets carry); `Topic same_as Concept`.
    Approve {
        topic: String,
    },
    New {
        label: String,
        definition: Option<String>,
    },
    Rename {
        slug: String,
        label: String,
    },
    Merge {
        from: String,
        into: String,
    },
    Retire {
        slug: String,
    },
    /// Undo of `Retire` and of `Merge` (T98-009).
    Restore {
        slug: String,
    },
    /// Takes another name (a merge's or a rename's) off a concept (T107-004).
    Unalias {
        slug: String,
        alias: String,
    },
    Lock {
        slug: String,
    },
    Unlock {
        slug: String,
    },
    Propose {
        label: String,
        definition: Option<String>,
    },
    /// A lead declines a proposal (its id).
    Reject {
        proposal: String,
    },
}

/// A label as the vocabulary compares it: lower-case, words joined by single spaces,
/// punctuation dropped (`"Invoice CSV-export!"` → `"invoice csv export"`).
pub fn normalise(label: &str) -> String {
    label
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A slug from a label: the normalised words joined by `-`, at most [`SLUG_MAX`].
pub fn slug_of(label: &str) -> Option<String> {
    let mut slug = normalise(label).replace(' ', "-");
    while slug.len() > SLUG_MAX {
        slug.pop();
    }
    let slug = slug.trim_end_matches('-').to_owned();
    (!slug.is_empty() && slug.is_ascii()).then_some(slug)
}

impl Vocabulary {
    /// An empty vocabulary at version 0 (nothing verified yet).
    pub fn empty() -> Self {
        Self {
            v: crate::FILE_VERSION,
            version: 0,
            concepts: Vec::new(),
            other: Default::default(),
        }
    }

    pub fn concept(&self, slug: &str) -> Option<&Concept> {
        self.concepts.iter().find(|c| c.slug == slug)
    }

    /// The concept a label names (exact normalised label, alias or slug), following
    /// `replaced_by` to the live concept: a label written against an older version still
    /// resolves (§8.2 compatibility rule).
    pub fn resolve(&self, label: &str) -> Option<&Concept> {
        let wanted = normalise(label);
        if wanted.is_empty() {
            return None;
        }
        let names = |c: &&Concept| {
            normalise(&c.label) == wanted
                || normalise(&c.slug) == wanted
                || c.aliases.iter().any(|a| normalise(a) == wanted)
        };
        // A live concept that names it first; then a retired one, followed to its replacement.
        let found = (self.concepts.iter())
            .filter(|c| c.status == ConceptStatus::Active)
            .find(names)
            .or_else(|| self.concepts.iter().find(names))?;
        let mut current = found;
        for _ in 0..self.concepts.len() {
            match current.replaced_by.as_deref().and_then(|s| self.concept(s)) {
                Some(next) if next.slug != current.slug => current = next,
                _ => break,
            }
        }
        Some(current)
    }

    fn concept_mut(&mut self, slug: &str) -> crate::Result<&mut Concept> {
        self.concepts
            .iter_mut()
            .find(|c| c.slug == slug)
            .ok_or_else(|| crate::TeamError::Invalid(format!("no concept {slug:?}")))
    }

    /// A lead's verb as an edit of this file (§8.2): `version` bumped when anything changed.
    /// `Propose` and `Reject` touch proposals, not this file (see [`crate::run_verb`]); `Approve`
    /// takes the label of the topic (`topic:<slug>` → its slug's words). `today` is `YYYY-MM-DD`.
    pub fn apply(&mut self, verb: &OntologyVerb, author: &str, today: &str) -> crate::Result<()> {
        let bad = |why: String| Err(crate::TeamError::Invalid(why));
        let check_label = |label: &str| {
            let n = label.trim().chars().count();
            if n == 0 || n > LABEL_MAX || label.contains('\n') {
                return Err(crate::TeamError::Invalid(format!(
                    "a concept's label is 1 to {LABEL_MAX} characters"
                )));
            }
            Ok(label.trim().to_owned())
        };
        let check_definition = |d: &Option<String>| match d {
            Some(d) if d.chars().count() > DEFINITION_MAX => Err(crate::TeamError::Invalid(
                format!("a definition is at most {DEFINITION_MAX} characters"),
            )),
            d => Ok(d.clone().filter(|d| !d.trim().is_empty())),
        };
        let add = |vocab: &mut Vocabulary, label: String, definition: Option<String>| {
            let Some(slug) = slug_of(&label) else {
                return bad(format!("{label:?} makes no slug"));
            };
            if vocab.resolve(&label).is_some() || vocab.concept(&slug).is_some() {
                return bad(format!("a concept already names {label:?}"));
            }
            if vocab.concepts.len() >= CONCEPTS_MAX {
                return bad(format!(
                    "the vocabulary holds {CONCEPTS_MAX} concepts at most"
                ));
            }
            vocab.concepts.push(Concept {
                slug,
                label,
                definition,
                status: ConceptStatus::Active,
                locked: false,
                aliases: Vec::new(),
                since: today.to_owned(),
                author: Some(author.to_owned()),
                replaced_by: None,
                other: Default::default(),
            });
            Ok(())
        };
        match verb {
            OntologyVerb::Approve { topic } => {
                let words = topic
                    .strip_prefix("topic:")
                    .unwrap_or(topic)
                    .replace('-', " ");
                add(self, check_label(&words)?, None)?;
            }
            OntologyVerb::New { label, definition } => {
                add(self, check_label(label)?, check_definition(definition)?)?;
            }
            OntologyVerb::Rename { slug, label } => {
                let label = check_label(label)?;
                if let Some(other) = self.resolve(&label)
                    && other.slug != *slug
                {
                    return bad(format!("{label:?} already names {}", other.slug));
                }
                let c = self.concept_mut(slug)?;
                let old = std::mem::replace(&mut c.label, label);
                if normalise(&old) != normalise(&c.label) && !c.aliases.contains(&old) {
                    c.aliases.push(old);
                }
            }
            OntologyVerb::Merge { from, into } => {
                if from == into {
                    return bad("a concept is not merged into itself".into());
                }
                if self.concept_mut(into)?.status == ConceptStatus::Retired {
                    return bad(format!("{into} is retired: merge into an active concept"));
                }
                let c = self.concept_mut(from)?;
                if let Some(other) = &c.replaced_by {
                    return bad(format!("{from} is already merged into {other}"));
                }
                c.status = ConceptStatus::Retired;
                c.replaced_by = Some(into.clone());
                let mut names = vec![c.label.clone()];
                names.extend(c.aliases.iter().cloned());
                let target = self.concept_mut(into)?;
                for name in names {
                    if !target.aliases.contains(&name)
                        && normalise(&name) != normalise(&target.label)
                    {
                        target.aliases.push(name);
                    }
                }
            }
            OntologyVerb::Retire { slug } => {
                let c = self.concept_mut(slug)?;
                if c.status == ConceptStatus::Retired {
                    return bad(format!("{slug} is already retired"));
                }
                c.status = ConceptStatus::Retired;
            }
            OntologyVerb::Restore { slug } => {
                let c = self.concept_mut(slug)?;
                if c.status == ConceptStatus::Active {
                    return bad(format!("{slug} is not retired"));
                }
                c.status = ConceptStatus::Active;
                c.replaced_by = None;
                // A merge gave its names to another concept (and that one's merge to a third).
                let mut names = vec![c.label.clone()];
                names.extend(c.aliases.iter().cloned());
                for other in self.concepts.iter_mut().filter(|o| o.slug != *slug) {
                    other.aliases.retain(|a| !names.contains(a));
                }
            }
            OntologyVerb::Unalias { slug, alias } => {
                let c = self.concept_mut(slug)?;
                let (before, gone) = (c.aliases.len(), normalise(alias));
                c.aliases.retain(|a| normalise(a) != gone);
                if c.aliases.len() == before {
                    return bad(format!("{slug} has no other name {alias:?}"));
                }
            }
            OntologyVerb::Lock { slug } | OntologyVerb::Unlock { slug } => {
                let lock = matches!(verb, OntologyVerb::Lock { .. });
                let c = self.concept_mut(slug)?;
                if c.locked == lock {
                    let is = if lock { "already" } else { "not" };
                    return bad(format!("{slug} is {is} locked"));
                }
                c.locked = lock;
            }
            OntologyVerb::Propose { .. } | OntologyVerb::Reject { .. } => {
                return bad("proposals are files of their own".into());
            }
        }
        for c in &mut self.concepts {
            if c.aliases.len() > ALIASES_MAX {
                let extra = c.aliases.len() - ALIASES_MAX;
                c.aliases.drain(..extra);
            }
        }
        self.version += 1;
        Ok(())
    }

    /// The caps a reader checks (a hand-edited file may break them).
    pub fn check(&self) -> crate::Result<()> {
        let bad = |why: String| Err(crate::TeamError::Invalid(format!("vocabulary: {why}")));
        if self.concepts.len() > CONCEPTS_MAX {
            return bad(format!("above {CONCEPTS_MAX} concepts"));
        }
        for c in &self.concepts {
            let slug_ok = !c.slug.is_empty()
                && c.slug.len() <= SLUG_MAX
                && (c.slug.chars())
                    .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-');
            if !slug_ok
                || c.label.chars().count() > LABEL_MAX
                || c.definition
                    .as_ref()
                    .is_some_and(|d| d.chars().count() > DEFINITION_MAX)
                || c.aliases.len() > ALIASES_MAX
            {
                return bad(format!("concept {:?} breaks a cap", c.slug));
            }
        }
        Ok(())
    }
}
