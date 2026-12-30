//! `/diff [staged|all|session] [--stat]`: the uncommitted changes from git (read-only), or the
//! edits this session's tools made. Also the git helpers of `/review` and `/security-review`.

use std::path::Path;
use std::time::{Duration, Instant};

use hae_protocol::commands::{CommandDef, Group};
use serde_json::json;

use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "diff",
        summary: "show uncommitted changes (staged, all, session; --stat)",
        group: Group::Review,
        args: "[staged|all|session] [--stat]",
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

/// Lines of a `/diff` reply; the rest is counted, not shown.
const MAX_LINES: usize = 500;

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let mut kind = "unstaged";
    let mut stat = false;
    for word in args.split_whitespace() {
        match word {
            "--stat" => stat = true,
            "staged" | "all" | "session" if kind == "unstaged" => kind = word,
            _ => {
                return Err(format!(
                    "/diff: unknown argument {word}; usage: /diff [staged|all|session] [--stat]"
                ));
            }
        }
    }
    let text = if kind == "session" {
        session_diff(&ctx.live.edits, stat)
    } else if ctx.loaded.no_project {
        return Err(format!("/diff: {}", super::NO_FOLDER));
    } else {
        let mut git_args = match kind {
            "staged" => vec!["--cached"],
            "all" => vec!["HEAD"],
            _ => vec![],
        };
        if stat {
            git_args.push("--stat");
        }
        git_diff(&ctx.cwd, &git_args).map_err(|e| format!("/diff: {e}"))?
    };
    if text.trim().is_empty() {
        let hint = match kind {
            "unstaged" => " (/diff all includes staged changes)",
            _ => "",
        };
        let what = if kind == "session" {
            "no edits in this session"
        } else {
            "no changes"
        };
        return Ok(Reply::plain(format!("{what} ({kind}){hint}")));
    }
    let (shown, omitted) = cap_lines(&text, MAX_LINES);
    let mut shown = shown.to_owned();
    if omitted > 0 {
        shown.push_str(&format!(
            "\n… {omitted} more lines (git diff shows them all)"
        ));
    }
    // `data.diff` tells a front end the text is a diff to colour.
    Ok(Reply::plain(shown)
        .with_data(json!({ "diff": kind, "stat": stat, "omitted_lines": omitted })))
}

/// The diffs the edit tools reported, file by file; with `stat`, `path +added -removed`.
fn session_diff(edits: &[(String, String)], stat: bool) -> String {
    let mut out = String::new();
    for (path, diff) in edits {
        if stat {
            let count = |c: char| {
                diff.lines()
                    .filter(|l| l.starts_with(c) && !l.starts_with("+++") && !l.starts_with("---"))
                    .count()
            };
            out.push_str(&format!("{path} +{} -{}\n", count('+'), count('-')));
        } else {
            out.push_str(&format!("=== {path}\n{}\n", diff.trim_end()));
        }
    }
    out
}

/// The first `max` lines of `text` and how many were left out.
pub(super) fn cap_lines(text: &str, max: usize) -> (&str, usize) {
    match text.match_indices('\n').nth(max.saturating_sub(1)) {
        Some((end, _)) if end + 1 < text.len() => (&text[..end], text[end + 1..].lines().count()),
        _ => (text.trim_end_matches('\n'), 0),
    }
}

/// A git that runs longer is stopped (a huge repository, a lock): the command reports it.
const GIT_TIMEOUT: Duration = Duration::from_secs(20);

/// Repository config keys `/diff` runs with anyway, besides what the shared builder overrides:
/// `git_diff` passes `--no-ext-diff --no-textconv` (diff drivers, `diff.external`).
const NEUTRALISED: &[(&str, &str)] = &[("diff", "*")];

/// `git <args>` in `dir`, read-only and immune to repository-controlled programs (T43-006,
/// T49-001): built by `hae_knowledge::safe_git` (refused when the repository's own config
/// names a program; no system or global config; a cleared environment; every fixed-name program
/// key overridden), with [`GIT_TIMEOUT`].
pub(super) fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    use hae_knowledge::safe_git;
    let mut command = safe_git::command(dir, safe_git::Scope::Isolated, NEUTRALISED)
        .map_err(|e| format!("{e} (run it yourself)"))?;
    let mut child = command
        .args(args)
        .spawn()
        .map_err(|e| format!("cannot run git: {e}"))?;
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut buf);
            }
            buf
        })
    };
    let stdout = read(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = read(child.stderr.take().map(|p| Box::new(p) as _));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < GIT_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "git {} did not finish in {} s",
                    args.join(" "),
                    GIT_TIMEOUT.as_secs()
                ));
            }
            Err(e) => return Err(format!("cannot run git: {e}")),
        }
    };
    let (stdout, stderr) = (
        stdout.join().unwrap_or_default(),
        stderr.join().unwrap_or_default(),
    );
    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr);
        let first = stderr
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("failed");
        return Err(format!("git {}: {}", args.join(" "), first.trim()));
    }
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

/// `git diff <args>` without external diff drivers or textconv filters (they run configured
/// programs), and without `.env` files (T95-001: `/review` sends this to the model, and the
/// isolation keeps git from reading them; `.env.example` is left out too, as git's excludes have no
/// exception); an error that names the directory when it is not in a git work tree.
pub(super) fn git_diff(dir: &Path, args: &[&str]) -> Result<String, String> {
    if let Err(e) = git(dir, &["rev-parse", "--is-inside-work-tree"]) {
        if e.starts_with("the repository's git config") {
            return Err(e);
        }
        return Err(format!("{} is not inside a git repository", dir.display()));
    }
    let mut all = vec!["diff", "--no-ext-diff", "--no-textconv", "--no-color"];
    all.extend_from_slice(args);
    let left_out = env_pathspecs("top,exclude,icase");
    let mut shown = all.clone();
    shown.extend(["--", ":/"]);
    shown.extend(left_out.iter().map(String::as_str));
    let mut text = git(dir, &shown)?;
    // T95-007: said, not dropped in silence. By their time and size, since git may not read them.
    all.retain(|a| *a != "--stat");
    all.splice(..0, ["-c", "diff.autoRefreshIndex=false"]);
    all.extend(["--name-only", "-z", "--"]);
    let only = env_pathspecs("top,icase");
    all.extend(only.iter().map(String::as_str));
    let names = git(dir, &all)?;
    let names: Vec<&str> = names.split('\0').filter(|n| !n.is_empty()).collect();
    if !names.is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!(
            "[left out: {}. The lines of .env files are not shown here; `git diff` in your own terminal shows them]\n",
            names.join(", ")
        ));
    }
    Ok(text)
}

/// The names of `.env` files as git pathspecs with `magic` (`.env.example` too: git's have no
/// exception).
fn env_pathspecs(magic: &str) -> Vec<String> {
    hae_config::read_rules("")
        .into_iter()
        .filter(|(_, open)| !open)
        .map(|(pattern, _)| format!(":({magic}){pattern}"))
        .collect()
}

/// T95-004: the `.env` files the repository of `dir` keeps the content of, in any commit, stash or
/// the index, as paths of its work tree; none outside a repository. A git that cannot say (a
/// timeout, a config that runs programs) counts as one that keeps `.env`.
pub(crate) fn env_files_git_keeps(dir: &Path) -> Vec<String> {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_owned());
    let Some(top) = dir.ancestors().find(|a| a.join(".git").exists()) else {
        return Vec::new();
    };
    let only = env_pathspecs("top,icase");
    let ask = |args: &[&str]| {
        let mut args = args.to_vec();
        args.push("--");
        args.extend(only.iter().map(String::as_str));
        git(top, &args)
    };
    // `-m`: a stash is a merge commit.
    let log = [
        "log",
        "--all",
        "--reflog",
        "-m",
        "--format=",
        "--name-only",
        "-z",
    ];
    let names = match (ask(&log), ask(&["ls-files", "-z"])) {
        (Ok(log), Ok(index)) => format!("{log}\0{index}"),
        // No commit yet: only the index says.
        (Err(_), Ok(index)) if git(top, &["rev-parse", "--verify", "HEAD"]).is_err() => index,
        _ => ".env".to_owned(),
    };
    let mut kept: Vec<String> = names
        .split('\0')
        .map(|name| name.trim_start_matches('\n'))
        .filter(|name| hae_config::guarded_read(name))
        .map(|name| top.join(name).to_string_lossy().into_owned())
        .collect();
    kept.sort();
    kept.dedup();
    kept
}

/// T95-011: whether `id` is a blob in the repository of `dir`: a file's content, which git prints as
/// it is. A git that cannot say counts as yes; an id that names nothing is none.
pub(crate) fn is_blob(dir: &Path, id: &str) -> bool {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_owned());
    let Some(top) = dir.ancestors().find(|a| a.join(".git").exists()) else {
        return false;
    };
    match git(top, &["cat-file", "-t", id]) {
        Ok(kind) => kind.trim() == "blob",
        Err(e) => !e.contains("valid object name"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{ctx, reply};
    use super::*;

    #[test]
    fn caps_lines_and_counts_the_rest() {
        assert_eq!(cap_lines("a\nb\nc\n", 2), ("a\nb", 1));
        assert_eq!(cap_lines("a\nb\n", 2), ("a\nb", 0));
        assert_eq!(cap_lines("a", 2), ("a", 0));
    }

    #[test]
    fn session_diff_and_bad_arguments() {
        let mut ctx = ctx();
        assert_eq!(
            reply(&ctx, "/diff session"),
            ("no edits in this session (session)".into(), false)
        );
        ctx.live.edits.push((
            "src/a.rs".into(),
            "--- a\n+++ b\n@@ -1 +1 @@\n-x\n+y\n+z".into(),
        ));
        assert_eq!(
            reply(&ctx, "/diff session --stat"),
            ("src/a.rs +2 -1".into(), false)
        );
        assert!(
            reply(&ctx, "/diff session")
                .0
                .starts_with("=== src/a.rs\n--- a")
        );
        let (text, error) = reply(&ctx, "/diff everything");
        assert!(error && text.contains("usage: /diff"), "{text}");
    }
}
