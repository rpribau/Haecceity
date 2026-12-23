//! Dev-only (TK6): the fake GitHub as a process, for the web UI's real-binary end to end
//! (`ui/e2e/real-team.spec.ts`). Prints `http://127.0.0.1:<port>` on its first line, then reads
//! one command per line on stdin until it closes:
//! - `key <login> <public key line>`: a signing key on the account;
//! - `merge <n>`: pull request `<n>` of `acme/billing` merged and closed now;
//! - `repo <owner>/<name> <login> <role>` (TS2, GitHub only): an empty repository, `<login>`'s
//!   role there (`admin`, `write`, `read`, …).
//!
//! With `--gitea` (0.3.1 GT1) it serves the fake Gitea on plain HTTP instead (its API under
//! `/api/v1`); `key` then adds an SSH key to the account (refused when another account has it).
//!
//! Every answer is `ok` or `error: …` on stdout. Never a real host.

use std::io::Write;

use hae_fixture_forge::FakeForge;
use serde_json::json;
use tokio::io::AsyncBufReadExt;

fn now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // days since 1970 to a civil date (Howard Hinnant's algorithm), no dependency
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest / 60 % 60,
        rest % 60
    )
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let gitea = std::env::args().skip(1).any(|a| a == "--gitea");
    let forge = if gitea {
        FakeForge::start_gitea().await
    } else {
        FakeForge::start().await
    };
    println!("{}", forge.url());
    let _ = std::io::stdout().flush();
    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let words: Vec<&str> = line.split_whitespace().collect();
        let answer = match words.as_slice() {
            ["key", login, key @ ..] if !key.is_empty() && gitea => {
                match forge.with(|s| s.add_key(login, &key.join(" "), "hae")) {
                    Ok(_) => "ok".to_owned(),
                    Err(e) => format!("error: {e}"),
                }
            }
            ["key", login, key @ ..] if !key.is_empty() => {
                let key = key.join(" ");
                forge.with(|s| {
                    s.signing_keys.entry((*login).to_owned()).or_default().push(
                        json!({"id": 1, "title": "hae", "created_at": now_iso(), "key": key}),
                    );
                });
                "ok".to_owned()
            }
            ["repo", full, login, role] if !gitea => match full.split_once('/') {
                Some((owner, name)) => forge.with(|s| {
                    s.repos.insert(
                        (*full).to_owned(),
                        json!({"id": 990, "name": name, "full_name": full,
                               "owner": {"login": owner, "type": "Organization"},
                               "default_branch": "main", "has_issues": false, "size": 1}),
                    );
                    s.roles.insert(
                        ((*full).to_owned(), (*login).to_owned()),
                        (*role).to_owned(),
                    );
                    "ok".to_owned()
                }),
                None => "error: repo <owner>/<name> <login> <role>".to_owned(),
            },
            ["merge", n] => match n.parse::<u64>() {
                Ok(n) => forge.with(|s| {
                    let at = now_iso();
                    let Some(issue) = (s.issues.get_mut("acme/billing").into_iter().flatten())
                        .find(|i| i["number"] == n)
                    else {
                        return format!("error: no pull request #{n}");
                    };
                    issue["state"] = json!("closed");
                    issue["updated_at"] = json!(at);
                    issue["pull_request"]["merged_at"] = json!(at);
                    if gitea {
                        issue["pull_request"]["merged"] = json!(true);
                    }
                    if let Some(pr) = s.pulls.get_mut(&("acme/billing".to_owned(), n)) {
                        pr["merged"] = json!(true);
                        pr["merged_at"] = json!(at);
                        if gitea {
                            pr["state"] = json!("closed");
                            pr["updated_at"] = json!(at);
                        }
                    }
                    "ok".to_owned()
                }),
                Err(_) => "error: merge <number>".to_owned(),
            },
            _ => "error: key <login> <public key> | merge <n> | repo <owner>/<name> <login> <role>"
                .to_owned(),
        };
        println!("{answer}");
        let _ = std::io::stdout().flush();
    }
}
