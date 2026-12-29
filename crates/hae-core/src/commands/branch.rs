//! `/branch [title]` (also `/fork`): copy the saved session under a new id and continue in the
//! copy (`Op::LoadSession`); the original stays as it was, resumable with `/resume`.

use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};

use super::mode::INTERACTIVE;
use super::{Builtin, CommandCtx, Reply, saved_session};
use crate::run::new_session_id;

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "branch",
        aliases: &["fork"],
        summary: "continue in a copy of this session (also /fork)",
        group: Group::Session,
        args: "[title]",
        surfaces: INTERACTIVE,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let store = ctx.store.as_ref().ok_or("no session store")?;
    let mut copy = saved_session(ctx).map_err(|_| "/branch: nothing to branch yet".to_owned())?;
    let from = copy.id.clone();
    let title = match args.trim() {
        "" => format!("{} (branch)", copy.title.as_deref().unwrap_or(&from)),
        title => title.to_owned(),
    };
    copy.id = new_session_id();
    copy.title = Some(title.clone());
    copy.created_at = copy.updated_at;
    // AT2: a chat's pictures are deleted with it, so the copy has its own.
    store
        .copy_pictures(&from, &mut copy)
        .map_err(|e| format!("/branch: the chat's pictures were not copied: {e}"))?;
    store.save(&copy).map_err(|e| format!("/branch: {e}"))?;
    Ok(
        Reply::plain(format!("branched {from} into {} ({title})", copy.id))
            .with_data(serde_json::json!({ "from": from, "id": copy.id, "title": title }))
            .then(Op::LoadSession { id: copy.id }),
    )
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
