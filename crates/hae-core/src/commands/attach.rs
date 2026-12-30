//! `/attach find <text>`: the files and folders a front end's finder offers, and `/attach folder
//! <path>`: what a chosen folder gives (docs/design/ATTACH-STEER-IMAGES.md §5.1, §12.4; AT3b, over
//! [`crate::attach_folder`]).

use hae_protocol::commands::{Busy, CommandDef, Group};
use hae_protocol::visible;

use super::{Builtin, CommandCtx, Reply};
use crate::attach_folder::Project;

const USAGE: &str = "usage: /attach [find [--folders] <text> | folder <path>] [--json]";

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "attach",
        summary: "find a file or folder to attach",
        args: "find [--folders] <text> | folder <path> [--json]",
        takes_args: true,
        group: Group::Session,
        // `find` is answered in the op router from memory; `folder` beside it (`super::beside`).
        busy: Busy::Now,
        hidden: true,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let args = args.trim();
    let (args, json) = match args.strip_suffix("--json") {
        Some(rest) if rest.ends_with(char::is_whitespace) => (rest.trim(), true),
        _ => (args, false),
    };
    let (verb, rest) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
    let rest = rest.trim();
    let root = &ctx.loaded.project_root;
    // Read from the stores only for a card: `find` runs on the op router at every key.
    let secrets = match verb {
        "folder" => super::secrets_of(&ctx.loaded),
        _ => Vec::new(),
    };
    let project = Project {
        root,
        cwd: &ctx.cwd,
        extract: crate::knowledge::extract_config(&ctx.loaded.config.knowledge, root, Vec::new()),
        knowledge: ctx.knowledge.as_ref(),
        secrets: &secrets,
    };
    let data = match verb {
        "find" => match rest.strip_prefix("--folders") {
            Some(t) if t.is_empty() || t.starts_with(char::is_whitespace) => project.find(t, true),
            _ => project.find(rest, false),
        },
        "folder" if !rest.is_empty() => project.folder(rest),
        _ => return Err(USAGE.into()),
    };
    let text = if json {
        data.to_string()
    } else if verb == "find" {
        found(&data)
    } else if let Some(refused) = data["refused"].as_str() {
        return Err(refused.to_owned());
    } else {
        let files = match data["files"].as_u64() {
            Some(1) => "1 file · ".to_owned(),
            Some(n) => format!("{n} files · "),
            None => String::new(),
        };
        format!(
            "{}  {files}{}",
            visible(data["path"].as_str().unwrap_or_default()),
            data["state"].as_str().unwrap_or_default()
        )
    };
    Ok(Reply::plain(text).with_data(data))
}

fn found(data: &serde_json::Value) -> String {
    let entries = data["entries"].as_array().map_or(&[][..], Vec::as_slice);
    if entries.is_empty() {
        return match data["looking"] == true {
            true => "Looking…".into(),
            false => "Nothing here by that name".into(),
        };
    }
    (entries.iter())
        .map(|e| visible(e["path"].as_str().unwrap_or_default()))
        .collect::<Vec<_>>()
        .join("\n")
}
