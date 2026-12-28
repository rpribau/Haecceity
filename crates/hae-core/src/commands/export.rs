//! `/export [file] [md|json]`: write the session's transcript to a file: markdown by default, the
//! session JSON for `json` or a `.json` name. A relative name stays inside the working directory;
//! writing elsewhere takes an absolute path. An existing file is never overwritten.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};

use hae_protocol::Message;
use hae_protocol::commands::{CommandDef, Group};

use super::{Builtin, CommandCtx, Reply, saved_session};
use crate::session::Session;

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "export",
        summary: "write the conversation to a markdown or json file",
        group: Group::Session,
        args: "[file] [md|json]",
        takes_args: true,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let session = saved_session(ctx).map_err(|e| format!("/export: {e}"))?;
    // `<file> json` names the format apart from the file.
    let (args, format) = match args.rsplit_once(char::is_whitespace) {
        Some((file, "json")) => (file.trim_end(), Some(true)),
        Some((file, "md" | "markdown")) => (file.trim_end(), Some(false)),
        _ => (args, None),
    };
    let (name, json) = match args {
        "" | "md" | "markdown" => (format!("hae-{}.md", session.id), false),
        "json" => (format!("hae-{}.json", session.id), true),
        file => (
            file.to_owned(),
            format.unwrap_or_else(|| file.to_lowercase().ends_with(".json")),
        ),
    };
    let path = target(&ctx.cwd, Path::new(&name))?;
    let body = if json {
        serde_json::to_string_pretty(&session).map_err(|e| e.to_string())?
    } else {
        markdown(&session)
    };
    // `create_new`: refuses an existing file (or a link in its place) instead of overwriting it.
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => {
                format!("/export: {} exists; give another name", path.display())
            }
            _ => format!("/export: {}: {e}", path.display()),
        })?;
    file.write_all(body.as_bytes())
        .map_err(|e| format!("/export: {}: {e}", path.display()))?;
    let shown = path.display().to_string();
    let format = if json { "json" } else { "markdown" };
    Ok(
        Reply::plain(format!("exported the session to {shown} ({format})"))
            .with_data(serde_json::json!({ "path": shown, "format": format })),
    )
}

/// `name` under `cwd`; a relative name may not leave it (`..`, or a directory link pointing
/// out). An absolute path is the user's explicit choice and is taken as given.
fn target(cwd: &Path, name: &Path) -> Result<PathBuf, String> {
    if name.is_absolute() {
        return Ok(name.to_owned());
    }
    let outside = || {
        format!(
            "/export: {} is outside the working directory; give an absolute path to write there",
            name.display()
        )
    };
    if name
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(outside());
    }
    let path = cwd.join(name);
    let parent = path.parent().unwrap_or(cwd);
    let real = |p: &Path| {
        p.canonicalize()
            .map_err(|e| format!("/export: {}: {e}", p.display()))
    };
    if !real(parent)?.starts_with(real(cwd)?) {
        return Err(outside());
    }
    Ok(path)
}

/// The conversation as the user saw it: prompts, answers, tool calls and results. The system
/// prompt and reasoning are left out (the json export has everything).
fn markdown(session: &Session) -> String {
    let mut out = format!("# Session {}\n\n", session.id);
    if let Some(title) = &session.title {
        let _ = writeln!(out, "{title}\n");
    }
    let _ = writeln!(out, "agent: {} · model: {}\n", session.agent, session.model);
    for message in &session.messages {
        match message {
            Message::System { .. } => {}
            Message::User { content } => {
                let _ = writeln!(out, "## User\n\n{content}\n");
            }
            Message::Assistant {
                content,
                tool_calls,
                ..
            } => {
                out.push_str("## Assistant\n\n");
                if let Some(content) = content {
                    let _ = writeln!(out, "{content}\n");
                }
                for call in tool_calls {
                    let _ = writeln!(out, "Tool call `{}`:\n", call.name);
                    out.push_str(&fenced(&call.arguments));
                }
            }
            Message::Tool { content, .. } => {
                out.push_str("Tool result:\n\n");
                out.push_str(&fenced(content));
            }
        }
    }
    out
}

/// A code block whose fence is longer than any backtick run inside `text`.
fn fenced(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}\n{}\n{fence}\n\n", text.trim_end())
}

#[cfg(test)]
mod tests {
    use hae_protocol::{Message, ToolCall};

    use super::super::test_support::{ctx, reply};
    use super::*;
    use crate::session::SessionStore;

    fn saved(dir: &Path) -> super::super::CommandCtx {
        let store = SessionStore {
            dir: dir.join("sessions"),
        };
        let session = Session {
            id: "ses_1".into(),
            agent: "build".into(),
            model: "m".into(),
            messages: vec![
                Message::System {
                    content: "system prompt".into(),
                },
                Message::User {
                    content: "hi".into(),
                },
                Message::Assistant {
                    content: Some("ok".into()),
                    reasoning: Some("hidden".into()),
                    tool_calls: vec![ToolCall {
                        id: "c1".into(),
                        name: "read".into(),
                        arguments: "{\"path\":\"a\"}".into(),
                    }],
                },
                Message::Tool {
                    tool_call_id: "c1".into(),
                    content: "has ``` inside".into(),
                    is_error: false,
                    metadata: serde_json::Value::Null,
                },
            ],
            ..Session::default()
        };
        store.save(&session).unwrap();
        let mut ctx = ctx();
        ctx.store = Some(store);
        ctx.live.session_id = "ses_1".into();
        let cwd = dir.join("work");
        std::fs::create_dir_all(&cwd).unwrap();
        ctx.cwd = cwd;
        ctx
    }

    #[test]
    fn writes_markdown_then_refuses_to_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = saved(dir.path());
        let (text, error) = reply(&ctx, "/export");
        assert!(!error, "{text}");
        let written = std::fs::read_to_string(ctx.cwd.join("hae-ses_1.md")).unwrap();
        assert!(written.starts_with("# Session ses_1\n"), "{written}");
        assert!(written.contains("## User\n\nhi\n"));
        assert!(written.contains("Tool call `read`:\n\n```\n{\"path\":\"a\"}\n```"));
        assert!(written.contains("````\nhas ``` inside\n````"));
        assert!(!written.contains("system prompt") && !written.contains("hidden"));
        let (text, error) = reply(&ctx, "/export");
        assert!(error && text.contains("exists"), "{text}");
        assert_eq!(
            std::fs::read_to_string(ctx.cwd.join("hae-ses_1.md")).unwrap(),
            written
        );
    }

    /// T99: `<file> json` is a name and a format, not a file called `x.txt json`.
    #[test]
    fn a_file_and_a_format() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = saved(dir.path());
        assert!(!reply(&ctx, "/export x.json json").1);
        assert!(!reply(&ctx, "/export notes.txt json").1);
        assert!(!reply(&ctx, "/export my chat.md").1);
        let head = |name: &str| std::fs::read_to_string(ctx.cwd.join(name)).unwrap();
        assert!(head("x.json").starts_with('{') && head("notes.txt").starts_with('{'));
        assert!(head("my chat.md").starts_with("# Session"));
    }

    /// T99-005: a chat with no message has nothing to write, in those words.
    #[test]
    fn a_new_chat_has_nothing_to_export() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = saved(dir.path());
        ctx.live.session_id = "ses_new".into();
        let (text, error) = reply(&ctx, "/export");
        assert!(error);
        assert_eq!(text, "/export: this chat has no message yet");
    }

    #[test]
    fn json_is_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = saved(dir.path());
        assert!(!reply(&ctx, "/export json").1);
        assert!(!reply(&ctx, "/export t.JSON").1);
        assert!(
            std::fs::read_to_string(ctx.cwd.join("t.JSON"))
                .unwrap()
                .starts_with('{')
        );
        let text = std::fs::read_to_string(ctx.cwd.join("hae-ses_1.json")).unwrap();
        let back: Session = serde_json::from_str(&text).unwrap();
        assert_eq!(back.messages.len(), 4);
    }

    #[test]
    fn never_writes_outside_cwd_without_an_absolute_path() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = saved(dir.path());
        for name in ["../escape.md", "sub/../../escape.md"] {
            let (text, error) = reply(&ctx, &format!("/export {name}"));
            assert!(
                error && text.contains("outside the working directory"),
                "{text}"
            );
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path(), ctx.cwd.join("link")).unwrap();
            let (text, error) = reply(&ctx, "/export link/escape.md");
            assert!(
                error && text.contains("outside the working directory"),
                "{text}"
            );
        }
        assert!(!dir.path().join("escape.md").exists());
        // an absolute path is taken as given
        let absolute = dir.path().join("chosen.md");
        assert!(!reply(&ctx, &format!("/export {}", absolute.display())).1);
        assert!(absolute.exists());
    }
}
