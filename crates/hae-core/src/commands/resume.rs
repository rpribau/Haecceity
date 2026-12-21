//! `/resume [n|id|title]`: continue a saved session of this project in the same engine
//! (`Op::LoadSession`). Without an argument it lists them; the TUI opens its picker from the
//! reply's `data.sessions` (`hae-tui/src/resume.rs`).

use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};

use super::mode::INTERACTIVE;
use super::{Builtin, CommandCtx, Reply};
use crate::session::SessionSummary;

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "resume",
        aliases: &["continue"],
        summary: "continue a saved session of this project (also /continue)",
        group: Group::Session,
        args: "[n|id|title]",
        takes_args: true,
        surfaces: INTERACTIVE,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

/// Rows listed (and offered to the picker).
const LISTED: usize = 30;

/// This project's sessions with a prompt, newest first, without the current one.
fn sessions(ctx: &CommandCtx) -> Result<Vec<SessionSummary>, String> {
    let store = ctx.store.as_ref().ok_or("no session store")?;
    let root = &ctx.loaded.project_root;
    Ok(store
        .list()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| s.prompted && s.id != ctx.live.session_id)
        .filter(|s| s.project.as_ref() == Some(root))
        .take(LISTED)
        .collect())
}

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let sessions = sessions(ctx)?;
    if args.is_empty() {
        if sessions.is_empty() {
            return Ok(Reply::plain("no other saved session in this project"));
        }
        let rows: Vec<String> = sessions
            .iter()
            .enumerate()
            .map(|(i, s)| format!("  {}. {}  ({})", i + 1, label(s), s.id))
            .collect();
        let data: Vec<_> = sessions
            .iter()
            .map(
                |s| serde_json::json!({ "id": s.id, "title": s.title, "updated_at": s.updated_at }),
            )
            .collect();
        return Ok(Reply::plain(format!(
            "saved sessions, newest first:\n{}\nresume one with /resume <n|id|title>",
            rows.join("\n")
        ))
        .with_data(serde_json::json!({ "sessions": data })));
    }
    let wanted = args.to_lowercase();
    let found = args
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .and_then(|i| sessions.get(i))
        .or_else(|| sessions.iter().find(|s| s.id == args))
        .or_else(|| {
            let titled: Vec<_> = (sessions.iter())
                .filter(|s| s.title.as_ref().is_some_and(|t| t.to_lowercase() == wanted))
                .collect();
            (titled.len() == 1).then(|| titled[0])
        })
        .or_else(|| {
            let prefixed: Vec<_> = sessions.iter().filter(|s| s.id.starts_with(args)).collect();
            (prefixed.len() == 1).then(|| prefixed[0])
        });
    let Some(session) = found else {
        return Err(format!(
            "/resume: no saved session {args} in this project (/resume lists them)"
        ));
    };
    Ok(Reply::plain(format!("resuming {}", label(session)))
        .with_data(serde_json::json!({ "id": session.id }))
        .then(Op::LoadSession {
            id: session.id.clone(),
        }))
}

/// The title, or the id when it has none.
pub(super) fn label(s: &SessionSummary) -> String {
    s.title.clone().unwrap_or_else(|| s.id.clone())
}

#[cfg(test)]
mod tests {
    use hae_protocol::{Message, Op};

    use super::super::test_support::{ctx, full, reply};
    use crate::session::{Session, SessionStore};

    fn save(store: &SessionStore, id: &str, title: Option<&str>, project: &str, at: u64) {
        store
            .save(&Session {
                id: id.into(),
                title: title.map(Into::into),
                project: Some(project.into()),
                messages: vec![Message::User {
                    content: "hi".into(),
                }],
                updated_at: at,
                ..Session::default()
            })
            .unwrap();
    }

    #[test]
    fn lists_this_projects_sessions_and_loads_by_number_id_or_title() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore {
            dir: dir.path().into(),
        };
        save(&store, "ses_a", Some("Parser fix"), "/project", 1);
        save(&store, "ses_b", None, "/project", 2);
        save(&store, "ses_other", None, "/elsewhere", 3);
        save(&store, "ses_now", None, "/project", 4);
        let mut ctx = ctx();
        ctx.store = Some(store);
        ctx.live.session_id = "ses_now".into();
        let (text, error) = reply(&ctx, "/resume");
        assert!(!error);
        assert!(
            text.contains("Parser fix  (ses_a)") && text.contains("ses_b  (ses_b)"),
            "{text}"
        );
        assert!(
            !text.contains("ses_other") && !text.contains("ses_now"),
            "{text}"
        );
        let load = |id: &str| vec![Op::LoadSession { id: id.into() }];
        assert_eq!(full(&ctx, "/resume parser FIX").2, load("ses_a"));
        assert_eq!(full(&ctx, "/continue ses_b").2, load("ses_b"));
        // newest first
        assert_eq!(full(&ctx, "/resume 1").2, load("ses_b"));
        let (text, error, ops) = full(&ctx, "/resume ses_other");
        assert!(error && ops.is_empty(), "{text}");
    }
}
