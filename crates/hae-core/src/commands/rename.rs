//! `/rename <title>`: set the session's title (`Op::SetTitle`), shown by `/resume`.

use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};

use super::mode::INTERACTIVE;
use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "rename",
        summary: "set the session's title",
        group: Group::Session,
        args: "<title>",
        takes_args: true,
        surfaces: INTERACTIVE,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

/// Longest title kept, in chars.
const MAX_TITLE: usize = 100;

fn run(_: &CommandCtx, args: &str) -> Result<Reply, String> {
    if args.is_empty() {
        return Err("/rename needs a title: /rename <title>".to_owned());
    }
    // One line, no control characters: the title is shown in lists and the picker.
    let title: String = args
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TITLE)
        .collect();
    Ok(Reply::plain(format!("session title: {title}"))
        .with_data(serde_json::json!({ "title": title }))
        .then(Op::SetTitle { title }))
}

#[cfg(test)]
mod tests {
    use hae_protocol::Op;

    use super::super::test_support::{ctx, full};

    #[test]
    fn sets_a_one_line_title() {
        let (text, error, ops) = full(&ctx(), "/rename  fix the\tparser ");
        assert_eq!(
            (text.as_str(), error),
            ("session title: fix the parser", false)
        );
        assert_eq!(
            ops,
            [Op::SetTitle {
                title: "fix the parser".into()
            }]
        );
        assert!(full(&ctx(), "/rename").1);
    }
}
