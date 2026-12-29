//! AR1 (docs/design/V0.3.2-PART-B.md §7): what a `probable` commit holds of a chat. After a
//! build's `Derive::Produced`, the lines each such commit added are searched for the chat's own
//! runs of lines, by the fingerprints its journal keeps. The edge stays `probable` and says how
//! many were found; a commit is read once. No line of a commit or a chat is kept or logged.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use hae_knowledge::extract::git::added_runs;
use hae_knowledge::journal::{self, Line};
use hae_knowledge::prov::{Guess, PAIR_PATHS_MAX, PAIR_TIME, matched};
use hae_knowledge::{Batch, Hunk, Partly, Store, safe_git};

/// (Commit, path) pairs read in one build, the newest commits first.
pub const PAIRS_MAX: usize = 30;
/// The time one build gives them all.
pub const TIME_MAX: Duration = Duration::from_secs(5);

/// Read the `probable` commits nobody read yet, within [`PAIRS_MAX`] and [`TIME_MAX`]; the rest
/// wait for the next build. `true` when a commit was read.
pub fn read(
    store: &dyn Store,
    data_dir: &Path,
    root: &Path,
    now: u64,
    stop: &dyn Fn() -> bool,
) -> bool {
    let guesses = store.guessed().unwrap_or_default();
    // A repository git refuses now may be read later: nothing is marked.
    if guesses.is_empty()
        || safe_git::prepare(root, safe_git::Scope::Isolated, &[]).is_err()
        || !matches!(safe_git::locate(root, true), Ok(Some(_)))
    {
        return false;
    }
    let until = Instant::now() + TIME_MAX;
    let mut left = PAIRS_MAX;
    let mut journals: BTreeMap<String, Vec<Line>> = BTreeMap::new();
    let mut batch = Batch::default();
    for guess in &guesses {
        if stop() || Instant::now() >= until {
            break;
        }
        let lines = journals.entry(guess.session.clone()).or_insert_with(|| {
            journal::journal_path(data_dir, &guess.session)
                .map(|p| journal::read(&p))
                .unwrap_or_default()
        });
        let pairs: Vec<(&str, Vec<Hunk>)> = (guess.paths.iter())
            .map(|p| (p.as_str(), hunks_of(lines, p)))
            .filter(|(_, hunks)| !hunks.is_empty())
            .take(PAIR_PATHS_MAX)
            .collect();
        if pairs.len() > left {
            break;
        }
        left -= pairs.len();
        if let Some(partly) = partly_of(root, guess, &pairs, until) {
            batch.edges.push(guess.read(partly, now));
        }
    }
    if batch.edges.is_empty() {
        return false;
    }
    match store.apply(batch, now) {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(error = %e, "knowledge: a chat's part of a commit was not kept");
            false
        }
    }
}

/// The runs of lines the chat added to `path` that are long enough to prove anything.
fn hunks_of(lines: &[Line], path: &str) -> Vec<Hunk> {
    (lines.iter())
        .filter_map(|l| match l {
            Line::Change { path: p, hunks, .. } if p == path => Some(hunks),
            _ => None,
        })
        .flatten()
        .filter(|h| h.fp.is_some() && h.lines >= hae_knowledge::prov::RUN_LINES_MIN)
        .cloned()
        .collect()
}

/// What the commit holds of the chat over `pairs`; `None` when time ran out, so it is read again.
fn partly_of(
    root: &Path,
    guess: &Guess,
    pairs: &[(&str, Vec<Hunk>)],
    until: Instant,
) -> Option<Partly> {
    let mut sum = Partly::default();
    for (path, hunks) in pairs {
        let end = until.min(Instant::now() + PAIR_TIME);
        let git_time = end.saturating_duration_since(Instant::now());
        let runs = match added_runs(root, &guess.sha, path, git_time) {
            Some(runs) => runs,
            None if Instant::now() >= end => return None,
            // The clone does not hold it (a partial clone): nothing to prove, now or later.
            None => Vec::new(),
        };
        let found = matched(hunks, &runs, end);
        if Instant::now() >= until {
            return None;
        }
        sum.runs += found.runs;
        sum.of += found.of;
        sum.lines += found.lines;
    }
    // `of: 0`: read, none found.
    Some(match sum.runs {
        0 => Partly::default(),
        _ => sum,
    })
}
