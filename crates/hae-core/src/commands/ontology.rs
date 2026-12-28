//! `/ontology`: the team's vocabulary (docs/design/KNOWLEDGE-CORE-2.md §8.2, §10.1). No verb lists
//! the concepts (`--json`: `hae_team::views::OntologyView`); a lead's verbs (`approve`, `new`,
//! `rename`, `merge … into …`, `unalias`, `retire`, `lock`, `unlock`, `reject`) and anyone's `propose` edit
//! `team/ontology/` through the team repository (fetch, apply, sign, push; audit F11).

use hae_knowledge::{NodeKind, Relation};
use hae_protocol::commands::{CommandDef, Group};
use hae_protocol::visible;
use hae_team::views::{ConceptRow, OntologyView};
use hae_team::vocabulary::OntologyVerb;
use hae_team::vocabulary::PROPOSALS_DIR;
use hae_team::{Concept, ConceptProposal, ConceptStatus, Role, Verb};
use serde_json::Value;

use super::team::core;
use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "ontology",
        summary: "the team's concepts; a lead approves, renames, merges, drops a name, retires, locks",
        args: "[approve <topic|proposal id> | new <label> [-- <definition>] | rename <slug> <label> | merge <a> into <b> | unalias <slug> <other name> | retire|restore|lock|unlock <slug> | propose <label> [-- <definition>] | accept <id> [<hash>] | reject <id> | --json]",
        group: Group::Context,
        takes_args: true,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str = "usage: /ontology [approve <topic|proposal id> | new <label> [-- <definition>] | rename <slug> <label> | merge <a> into <b> | unalias <slug> <other name> | retire|restore|lock|unlock <slug> | propose <label> [-- <definition>] | accept <id> [<hash>] | reject <id>]";

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let team = core(ctx)?;
    let args = args.trim();
    // `--json` is the view's flag, alone: a verb's argument is taken exactly as sent, so a row's
    // id or label that ends in `--json` names that row (T44-019).
    if args.is_empty() || args == "--json" {
        return Ok(view(team));
    }
    if let Some(rest) = args.strip_prefix("accept ") {
        let mut words = rest.split_whitespace();
        let (Some(id), hash, None) = (words.next(), words.next(), words.next()) else {
            return Err(USAGE.into());
        };
        return accept(team, id, hash);
    }
    let verb = parse(args).ok_or(USAGE)?;
    if !matches!(verb, OntologyVerb::Propose { .. }) && team.role() != Role::Lead {
        return Err(
            "only a lead edits the vocabulary; /ontology propose <label> asks for a concept".into(),
        );
    }
    if let OntologyVerb::Approve { topic } = &verb {
        // T107-007: the list prints a proposal by its id.
        if proposal(&team.paths(), topic).is_some() {
            return accept(team, topic, None);
        }
        known_topic(&*team.store(), topic)?;
    }
    team.run_verb(&Verb::Ontology(verb)).map(Reply::plain)
}

/// `approve` takes a topic some record carries: any other text is a new concept, which `new`
/// makes with its definition (T98-010).
pub fn known_topic(store: &dyn hae_knowledge::Store, topic: &str) -> Result<(), String> {
    let slug = hae_team::vocabulary::slug_of(topic.strip_prefix("topic:").unwrap_or(topic));
    let live =
        |slug: String| matches!(store.node(&format!("topic:{slug}")), Ok(Some(n)) if n.live());
    if slug.is_some_and(live) {
        return Ok(());
    }
    Err(format!(
        "not done: no work record carries the topic {}; nothing was changed. A concept of your own is made with `new`",
        visible(topic)
    ))
}

/// The proposals in the team clone (`team/ontology/proposals/<id>.json`, as the last sync left
/// the clone), oldest first. A file whose `id` is not its name is withheld as malformed, so an id
/// names one file and one proposal (T44-013: the repository makes names unique, not ids).
pub(super) fn proposals(team: &hae_team::TeamPaths) -> Vec<ConceptProposal> {
    let dir = team.clone_dir().join(PROPOSALS_DIR);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<ConceptProposal> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let stem = path
                .file_name()?
                .to_str()?
                .strip_suffix(".json")?
                .to_owned();
            let p: ConceptProposal = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            (p.id == stem).then_some(p)
        })
        .collect();
    out.sort_by(|a, b| a.created.cmp(&b.created).then(a.id.cmp(&b.id)));
    out
}

/// The proposal `id` of the team clone.
pub fn proposal(team: &hae_team::TeamPaths, id: &str) -> Option<ConceptProposal> {
    proposals(team).into_iter().find(|p| p.id == id)
}

/// The verb that makes a proposal a concept; its file goes by `reject` after it.
pub fn accepts(p: &ConceptProposal) -> OntologyVerb {
    match &p.topic {
        Some(topic) => OntologyVerb::Approve {
            topic: topic.clone(),
        },
        None => OntologyVerb::New {
            label: p.label.clone(),
            definition: p.definition.clone(),
        },
    }
}

/// `/ontology accept <id> [<hash>]` (a lead): the proposal becomes a concept (`approve <topic>`
/// when it names one, else `new <label> -- <definition>`) and is consumed (the `reject` edit
/// removes its file), so it leaves the triage. With `hash` (the page's Approve always sends its
/// row's, T44-013), a proposal whose row would show something else is refused.
fn accept(team: &crate::team::TeamCore, id: &str, hash: Option<&str>) -> Result<Reply, String> {
    if team.role() != Role::Lead {
        return Err("only a lead accepts a proposal".into());
    }
    let p = proposal(&team.paths(), id).ok_or_else(|| format!("no proposal {}", visible(id)))?;
    if hash.is_some_and(|h| h != p.row_hash()) {
        return Err(format!(
            "proposal {} is not the one your row showed (it changed or was replaced); nothing was accepted. Reload the list.",
            visible(id)
        ));
    }
    let added = team.run_verb(&Verb::Ontology(accepts(&p)))?;
    // The concept is pushed by now: a failure to consume the proposal is said, not hidden.
    let removed = match team.run_verb(&Verb::Ontology(OntologyVerb::Reject { proposal: p.id })) {
        Ok(done) => format!("proposal consumed: {done}"),
        Err(e) => format!("the proposal is still listed, decline it later: {e}"),
    };
    Ok(Reply::plain(format!(
        "accepted {}: {added}; {removed}",
        visible(&p.label)
    )))
}

/// The verb of `args` (`-- ` separates a definition).
fn parse(args: &str) -> Option<OntologyVerb> {
    let (verb, rest) = args.split_once(char::is_whitespace)?;
    let rest = rest.trim();
    let labelled = || {
        let (label, definition) = match rest.split_once(" -- ") {
            Some((l, d)) => (l.trim(), Some(d.trim().to_owned())),
            None => (rest, None),
        };
        (!label.is_empty()).then(|| (label.to_owned(), definition))
    };
    let one = || (!rest.is_empty() && !rest.contains(char::is_whitespace)).then(|| rest.to_owned());
    Some(match verb {
        "approve" if !rest.is_empty() => OntologyVerb::Approve {
            topic: rest.to_owned(),
        },
        "new" => {
            let (label, definition) = labelled()?;
            OntologyVerb::New { label, definition }
        }
        "propose" => {
            let (label, definition) = labelled()?;
            OntologyVerb::Propose { label, definition }
        }
        "rename" => {
            let (slug, label) = rest.split_once(char::is_whitespace)?;
            OntologyVerb::Rename {
                slug: slug.to_owned(),
                label: label.trim().to_owned(),
            }
        }
        "merge" => {
            let (from, into) = rest.split_once(" into ")?;
            OntologyVerb::Merge {
                from: from.trim().to_owned(),
                into: into.trim().to_owned(),
            }
        }
        "unalias" => {
            let (slug, alias) = rest.split_once(char::is_whitespace)?;
            OntologyVerb::Unalias {
                slug: slug.to_owned(),
                alias: alias.trim().to_owned(),
            }
        }
        "retire" => OntologyVerb::Retire { slug: one()? },
        "restore" => OntologyVerb::Restore { slug: one()? },
        "lock" => OntologyVerb::Lock { slug: one()? },
        "unlock" => OntologyVerb::Unlock { slug: one()? },
        "reject" => OntologyVerb::Reject { proposal: one()? },
        _ => return None,
    })
}

/// The concepts of the team store (`Concept` nodes: `extra` holds the vocabulary entry's fields).
fn view(team: &crate::team::TeamCore) -> Reply {
    let store = team.store();
    let nodes = hae_team::kanban::nodes_of(&*store, &[NodeKind::Concept]).unwrap_or_default();
    let mut concepts: Vec<ConceptRow> = nodes
        .iter()
        .map(|n| {
            let mut entry = n.extra.clone();
            if !entry.is_object() {
                entry = Value::Object(Default::default());
            }
            entry["slug"] = n.key.trim_start_matches("concept:").into();
            entry["label"] = n.label.clone().into();
            let concept: Concept = serde_json::from_value(entry).unwrap_or_else(|_| Concept {
                slug: n.key.trim_start_matches("concept:").to_owned(),
                label: n.label.clone(),
                definition: (!n.text.is_empty()).then(|| n.text.clone()),
                status: ConceptStatus::Active,
                locked: false,
                aliases: Vec::new(),
                since: String::new(),
                author: n.author.clone(),
                replaced_by: None,
                other: Default::default(),
            });
            let sessions =
                hae_team::kanban::neighbours(&*store, n, Relation::About, false).map_or(0, |v| {
                    v.iter()
                        .filter(|(_, s)| s.kind == NodeKind::Session)
                        .count() as u64
                });
            ConceptRow { concept, sessions }
        })
        .collect();
    concepts.sort_by(|a, b| a.concept.slug.cmp(&b.concept.slug));
    let view = OntologyView {
        version: team.vocabulary_version(),
        lead: team.role() == Role::Lead,
        concepts,
        proposals: proposals(&team.paths())
            .into_iter()
            .map(Into::into)
            .collect(),
    };
    let mut out = vec![format!("vocabulary version {}", view.version)];
    for c in &view.concepts {
        out.push(format!(
            "{}{} {} · {} sessions{}{}",
            if c.concept.locked { "🔒 " } else { "" },
            c.concept.slug,
            visible(&c.concept.label),
            c.sessions,
            match (&c.concept.status, &c.concept.replaced_by) {
                (ConceptStatus::Retired, Some(into)) => format!(" (merged into {})", visible(into)),
                (ConceptStatus::Retired, None) => " (retired)".to_owned(),
                _ => String::new(),
            },
            // T107-004: what else is joined to it, and why.
            match (&c.concept.status, c.concept.aliases.as_slice()) {
                (ConceptStatus::Retired, _) | (_, []) => String::new(),
                (_, names) => format!(" · also {}", visible(&names.join(", "))),
            }
        ));
    }
    let also = |c: &&ConceptRow| {
        c.concept.status == ConceptStatus::Active && !c.concept.aliases.is_empty()
    };
    if view.lead
        && let Some(c) = view.concepts.iter().find(also)
    {
        out.push(format!(
            "a thing that says one of the names after \"also\" is joined to the concept · /ontology unalias {} {} takes one off",
            c.concept.slug,
            visible(&c.concept.aliases[0])
        ));
    }
    if view.concepts.is_empty() {
        out.push("no concepts yet · /ontology propose <label>".to_owned());
    }
    for p in &view.proposals {
        let (p, lead) = (&p.proposal, view.lead);
        out.push(format!(
            "proposed: {} · by {}{}{}",
            visible(&p.label),
            visible(&p.author),
            (p.definition.as_deref()).map_or_else(String::new, |d| format!(" · {}", visible(d))),
            if lead {
                format!(" · /ontology accept|reject {}", visible(&p.id))
            } else {
                String::new()
            }
        ));
    }
    let data = serde_json::to_value(&view).unwrap_or_default();
    Reply::plain(out.join("\n")).with_data(data)
}
