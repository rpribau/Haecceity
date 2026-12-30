//! `/copy`: an answer of the chat to the clipboard, as its markdown source
//! (docs/design/V0.3.2-PART-B.md §3.3). Through the terminal itself (OSC 52), or on macOS in
//! Terminal.app, which ignores that, through `/usr/bin/pbcopy`.

use std::io::Write as _;
use std::process::{Command as Process, Stdio};

use base64::Engine as _;
use hae_protocol::Op;
use hae_protocol::commands::{Busy, CommandDef, Group};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use super::{Command, FRONTEND};
use crate::AppState;
use crate::app::Block;
use crate::attach::Panel;

pub(super) const COMMAND: Command = Command {
    def: CommandDef {
        name: "copy",
        summary: "copy an answer, or its last code block",
        args: "[<n> | code]",
        group: Group::Session,
        busy: Busy::Now,
        ..FRONTEND
    },
    run,
};

/// The most base64 every terminal is said to take in one OSC 52.
const MAX_BASE64: usize = 74_000;
/// By its absolute path: a project cannot plant one on `PATH`.
const PBCOPY: &str = "/usr/bin/pbcopy";

fn run(s: &mut AppState, args: &str) -> Option<Option<Op>> {
    let done = copy(s, args);
    if !s.busy {
        let typed = format!("/copy {args}");
        s.push(Block::Panel(Panel::Said(typed.trim_end().to_owned())));
    }
    match done {
        Ok(said) => s.push(Block::Panel(Panel::Copied(said))),
        Err(why) => s.notice(&why, true),
    }
    Some(None)
}

/// What the person asked for, on its way to the clipboard, and the words that say so.
fn copy(s: &mut AppState, args: &str) -> Result<String, String> {
    let (what, source) = pick(&answers(s), args)?;
    let (text, removed) = for_copy(&source);
    let chars = commas(text.chars().count());
    let how = if s.pbcopy {
        pbcopy(&text).map_err(|e| format!("not copied: {PBCOPY}: {e}"))?;
        "put on the clipboard with pbcopy"
    } else {
        let sent = base64::engine::general_purpose::STANDARD.encode(&text);
        if sent.len() > MAX_BASE64 {
            return Err(format!(
                "too long to copy through the terminal ({chars} characters): use /export"
            ));
        }
        s.to_terminal = Some(format!("\x1b]52;c;{sent}\x07"));
        "sent to your terminal, which does not say whether it took it: if it does not paste, use /export"
    };
    let left_out = match removed {
        0 => String::new(),
        1 => "; 1 control character removed".to_owned(),
        n => format!("; {} control characters removed", commas(n)),
    };
    Ok(format!(
        "copied {what} ({chars} characters){left_out}; {how}"
    ))
}

/// The answer of each turn, the newest first: the last text of the turn. A turn that runs has none yet.
fn answers(s: &AppState) -> Vec<&str> {
    let mut out = Vec::new();
    let mut taken = s.busy;
    for entry in s.entries.iter().rev() {
        match &entry.block {
            Block::User(_) => taken = false,
            Block::Assistant(text) if !taken && !text.trim().is_empty() => {
                out.push(text.as_str());
                taken = true;
            }
            _ => {}
        }
    }
    out
}

fn pick(answers: &[&str], args: &str) -> Result<(String, String), String> {
    let n = match args {
        "" | "code" => 1,
        n => (n.parse().ok().filter(|n| *n > 0)).ok_or("usage: /copy [<n> | code]")?,
    };
    let answer = match (answers.get(n - 1), answers.len()) {
        (Some(answer), _) => *answer,
        (None, 0) => return Err("there is no answer to copy yet".into()),
        (None, 1) => return Err("this chat has 1 answer".into()),
        (None, have) => return Err(format!("this chat has {have} answers")),
    };
    if args == "code" {
        let code = last_code(answer).ok_or("the last answer has no code block")?;
        return Ok(("the last code block of the last answer".into(), code));
    }
    let what = match n {
        1 => "the last answer".into(),
        n => format!("answer {n} from the end"),
    };
    Ok((what, answer.to_owned()))
}

/// Without the end of its last line: a pasted command waits for Enter.
fn last_code(markdown: &str) -> Option<String> {
    let (mut last, mut open) = (None, None::<String>);
    for event in Parser::new_ext(markdown, crate::markdown::OPTIONS) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => open = Some(String::new()),
            Event::Text(text) => {
                if let Some(code) = &mut open {
                    code.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => last = open.take(),
            _ => {}
        }
    }
    last.map(|code| code.strip_suffix('\n').unwrap_or(&code).to_owned())
}

/// `text` without its control characters (but newline and tab) and bidi marks, and how many
/// there were: model text must not carry an escape sequence or a false order into a paste.
fn for_copy(text: &str) -> (String, usize) {
    let mut removed = 0;
    let kept = text
        .chars()
        .filter(|c| {
            let hidden = (c.is_control() && !matches!(c, '\n' | '\t'))
                || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
            removed += usize::from(hidden);
            !hidden
        })
        .collect();
    (kept, removed)
}

fn pbcopy_command() -> Process {
    let mut command = hae_config::child::std_command(PBCOPY);
    // It reads its input in the locale's encoding.
    command.env("LC_ALL", "en_US.UTF-8");
    command
}

fn pbcopy(text: &str) -> std::io::Result<()> {
    let mut child = pbcopy_command()
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let written = child.stdin.take().map(|mut i| i.write_all(text.as_bytes()));
    let status = child.wait()?;
    written.transpose()?;
    match status.success() {
        true => Ok(()),
        false => Err(std::io::Error::other(status.to_string())),
    }
}

fn commas(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_starts_no_program_found_on_path() {
        let command = pbcopy_command();
        assert_eq!(command.get_program(), PBCOPY);
        assert!(std::path::Path::new(PBCOPY).is_absolute());
        assert_eq!(command.get_args().count(), 0);
    }
}
