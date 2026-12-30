//! `/branch [--at <n>] [title]` (also `/fork`): copy the saved session, or its turns 1 to `n`, under
//! a new id and continue in the copy (`Op::LoadSession`); the original stays as it was, resumable
//! with `/resume`. No file is touched and no checkpoint is copied (docs/design/REWIND.md D21).

use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};

use super::mode::INTERACTIVE;
use super::{Builtin, CommandCtx, Reply, saved_session};
use crate::checkpoints::Checkpoints;
use crate::run::new_session_id;

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "branch",
        aliases: &["fork"],
        summary: "continue in a copy of this session (also /fork)",
        group: Group::Session,
        args: "[--at <n>] [title]",
        surfaces: INTERACTIVE,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let store = ctx.store.as_ref().ok_or("no session store")?;
    let mut copy = saved_session(ctx).map_err(|_| "/branch: nothing to branch yet".to_owned())?;
    let from = copy.id.clone();
    let (at, title) = parse(args)?;
    if let Some(n) = at {
        let starts = crate::knowledge::turn_starts(&copy);
        if n == 0 || n as usize > starts.len() {
            return Err(super::rewind::no_such_turn(starts.len(), n));
        }
        if let Some(&next) = starts.get(n as usize) {
            crate::rewind::cut(&mut copy, next);
        }
    }
    let title = match title {
        "" => format!("{} (branch)", copy.title.as_deref().unwrap_or(&from)),
        title => title.to_owned(),
    };
    copy.id = new_session_id();
    // Nobody went back in the copy: 0.3.1 opens it (REWIND.md D23).
    copy.went_back = 0;
    copy.title = Some(title.clone());
    copy.created_at = copy.updated_at;
    // AT2: a chat's pictures are deleted with it, so the copy has its own.
    store
        .copy_pictures(&from, &mut copy)
        .map_err(|e| format!("/branch: the chat's pictures were not copied: {e}"))?;
    store.save(&copy).map_err(|e| format!("/branch: {e}"))?;
    let mut data = serde_json::json!({ "from": from, "id": copy.id, "title": title });
    let mut said = format!("branched {from} into {} ({title})", copy.id);
    if let Some(n) = at {
        data["at"] = n.into();
        said = format!(
            "branched {from}, turns 1 to {n}, into {} ({title}). No file was changed.",
            copy.id
        );
        // The model is told with the first message; without it the branch is still a branch.
        if let Err(e) = Checkpoints::beside(store).set_note(&copy.id, crate::rewind::BRANCHED) {
            tracing::warn!(error = %e, "the model will not be told that the chat is a branch");
        }
    }
    Ok(Reply::plain(said)
        .with_data(data)
        .then(Op::LoadSession { id: copy.id }))
}

/// The turn after `--at`, when the arguments start with it, and the title.
fn parse(args: &str) -> Result<(Option<u32>, &str), String> {
    let args = args.trim();
    let (first, rest) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
    if first != "--at" {
        return Ok((None, args));
    }
    let rest = rest.trim_start();
    let (n, title) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let n = n
        .parse()
        .map_err(|_| "usage: /branch [--at <n>] [title]".to_owned())?;
    Ok((Some(n), title.trim()))
}

#[cfg(test)]
mod tests {
    use hae_protocol::{Message, Op};

    use super::super::test_support::{ctx, full};
    use crate::session::{Session, SessionStore};

    #[test]
    fn copies_the_session_and_loads_the_copy() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore {
            dir: dir.path().into(),
        };
        let mut ctx = ctx();
        ctx.store = Some(store.clone());
        ctx.live.session_id = "ses_1".into();
        assert!(full(&ctx, "/branch").1, "nothing saved yet");
        let messages = vec![Message::user("hi")];
        store
            .save(&Session {
                id: "ses_1".into(),
                messages: messages.clone(),
                ..Session::default()
            })
            .unwrap();
        let (text, error, ops) = full(&ctx, "/fork try b");
        assert!(!error, "{text}");
        let [Op::LoadSession { id }] = ops.as_slice() else {
            panic!("{ops:?}")
        };
        let copy = store.load(id).unwrap();
        assert_ne!(id, "ses_1");
        assert_eq!(
            (copy.title.as_deref(), copy.messages),
            (Some("try b"), messages)
        );
        assert_eq!(store.load("ses_1").unwrap().title, None);
    }
}
