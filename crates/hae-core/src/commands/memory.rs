//! `/memory`: the instruction files the prompt loads (`AGENTS.md` chain, global `AGENTS.md`,
//! `.hae/learned.md` and its cap, `instructions` entries), with their sizes. Read from
//! disk now, with the engine's own loader, so an edit since start shows. AG3 extends this
//! command with `pending | approve <n> | reject <n>` (docs/design/HAE-SCOPE.md C12): the
//! memory writes the model staged, shown escaped, applied or dropped only by this command.

use hae_protocol::commands::{Busy, CommandDef, Group};

use super::{Builtin, CommandCtx, Reply};
use crate::{LEARNED_CAP, LEARNED_FILE, load_instructions};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "memory",
        summary: "instruction files, memory, and the memory writes waiting for approval",
        args: "[pending | approve <n> | reject <n>]",
        group: Group::Memory,
        busy: Busy::Wait,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let dir = ctx.store.as_ref().and_then(crate::memory::dir);
    let words: Vec<&str> = args.split_whitespace().collect();
    let number = |n: &str| {
        n.parse::<usize>()
            .map_err(|_| format!("/memory {}: <n> is a pending item number", words[0]))
    };
    let dir_or_err = || {
        dir.clone()
            .ok_or("no data directory: memory is off".to_owned())
    };
    match words.as_slice() {
        [] => {}
        ["pending"] => return Ok(pending_reply(&dir_or_err()?)),
        ["approve", n] => {
            let text =
                crate::memory::approve(&dir_or_err()?, number(n)?, &super::config::secrets(ctx))?;
            return Ok(Reply::plain(text));
        }
        ["reject", n] => {
            return Ok(Reply::plain(crate::memory::reject(
                &dir_or_err()?,
                number(n)?,
            )?));
        }
        _ => return Err("usage: /memory [pending | approve <n> | reject <n>]".into()),
    }
    let mut warnings = Vec::new();
    let files = load_instructions(
        &ctx.loaded.project_root,
        &ctx.cwd,
        &ctx.loaded.config,
        &mut warnings,
    );
    let mut lines = vec![if files.is_empty() {
        "no instruction files loaded (AGENTS.md in the project, the global AGENTS.md, \
         .hae/learned.md)"
            .to_owned()
    } else {
        "instruction files, in prompt order".to_owned()
    }];
    let mut rows = Vec::new();
    for (path, content) in &files {
        lines.push(format!("  {:>7} bytes  {}", content.len(), path.display()));
        rows.push(
            serde_json::json!({ "path": path.display().to_string(), "bytes": content.len() }),
        );
    }
    lines.push(format!(
        "{LEARNED_FILE} is capped at {LEARNED_CAP} bytes{}",
        if ctx.loaded.config.extensions.project {
            ""
        } else {
            " (not loaded: extensions.project is off)"
        }
    ));
    if let Some(dir) = &dir {
        lines.push(format!("memory (read at session start): {}", dir.display()));
        for (file, cap) in [
            (crate::memory::SOUL_FILE, crate::memory::SOUL_CAP),
            ("MEMORY.md", crate::memory::MEMORY_CAP),
            ("USER.md", crate::memory::USER_CAP),
        ] {
            let size = std::fs::read_to_string(dir.join(file)).map(|t| t.chars().count());
            lines.push(match size {
                Ok(n) => format!("  {n:>7} chars  {file} (cap {cap})"),
                Err(_) => format!("  {:>7}        {file} (none; cap {cap})", "-"),
            });
        }
        let n = crate::memory::pending(dir).len();
        if n > 0 {
            lines.push(format!("{n} pending memory writes: /memory pending"));
        }
    }
    lines.extend(warnings.iter().map(|w| format!("warning: {w}")));
    Ok(Reply::plain(lines.join("\n")).with_data(serde_json::json!({
        "files": rows,
        "learned_cap": LEARNED_CAP,
        "warnings": warnings,
    })))
}

/// The staged writes, numbered, each value quoted and escaped: exactly what approval stores.
fn pending_reply(dir: &std::path::Path) -> Reply {
    let all = crate::memory::pending(dir);
    if all.is_empty() {
        return Reply::plain("no pending memory writes")
            .with_data(serde_json::json!({ "pending": [] }));
    }
    let mut lines = vec![format!(
        "{} pending memory writes (written by the model; nothing is saved until you approve):",
        all.len()
    )];
    let mut rows = Vec::new();
    for (i, change) in all.iter().enumerate() {
        lines.push(format!("  {}. {}", i + 1, change.describe()));
        rows.push(serde_json::json!({
            "n": i + 1,
            "action": change.action,
            "file": change.target.file(),
            "content": change.content,
            "old_text": change.old_text,
        }));
    }
    lines.push(
        "/memory approve <n> saves one for later sessions; /memory reject <n> drops it".into(),
    );
    Reply::plain(lines.join("\n")).with_data(serde_json::json!({ "pending": rows }))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{ctx, reply};

    #[test]
    fn lists_files_sizes_and_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join(".hae")).unwrap();
        std::fs::write(root.join("AGENTS.md"), "12345").unwrap();
        std::fs::write(root.join("src/AGENTS.md"), "abc").unwrap();
        std::fs::write(root.join(".hae/learned.md"), "x\n".repeat(3000)).unwrap();
        let mut ctx = ctx();
        ctx.loaded.project_root = root.clone();
        ctx.cwd = root.join("src");
        let (text, error) = reply(&ctx, "/memory");
        assert!(!error);
        let root = root.display();
        assert!(
            text.contains(&format!(
                "\n        5 bytes  {root}/AGENTS.md\n        3 bytes  {root}/src/AGENTS.md\n"
            )),
            "{text}"
        );
        assert!(
            text.contains(&format!("     4096 bytes  {root}/.hae/learned.md")),
            "{text}"
        );
        assert!(
            text.contains(".hae/learned.md is capped at 4096 bytes\n"),
            "{text}"
        );
        assert!(
            text.ends_with("warning: learned.md is over 4 KiB; only the first 4096 bytes are used"),
            "{text}"
        );
    }

    #[test]
    fn says_when_nothing_is_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = ctx();
        ctx.loaded.project_root = dir.path().to_owned();
        ctx.cwd = dir.path().to_owned();
        ctx.loaded.config.extensions.project = false;
        let (text, _) = reply(&ctx, "/memory");
        assert!(text.starts_with("no instruction files loaded"), "{text}");
        assert!(
            text.contains("(not loaded: extensions.project is off)"),
            "{text}"
        );
    }
}
