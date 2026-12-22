//! Custom command expansion.

use std::path::Path;

use hae_config::CommandConfig;

use crate::CoreError;

/// Expand `command.template`: `$ARGUMENTS` → `arguments`; `$1`..`$9` → whitespace-split
/// arguments; `@path` → file content; `` !`cmd` `` → stdout of `cmd` run in `project_root`.
/// `@path` is read only from the template and the arguments, never from a substitution's output
/// (T42-006: that output is project data and may name any file); the output goes in verbatim.
pub async fn expand_command(
    command: &CommandConfig,
    arguments: &str,
    project_root: &Path,
) -> Result<String, CoreError> {
    let text = with_arguments(command, arguments);
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("!`") {
        let Some(len) = rest[start + 2..].find('`') else {
            break;
        };
        out.push_str(&with_files(&rest[..start], project_root));
        out.push_str(&run_shell(&rest[start + 2..start + 2 + len], project_root).await?);
        rest = &rest[start + 2 + len + 1..];
    }
    out.push_str(&with_files(rest, project_root));
    Ok(out)
}

/// `text` with each `@path` that names a readable file (from `root`) replaced by its content.
fn with_files(text: &str, root: &Path) -> String {
    let mut expanded = String::new();
    let mut last = 0;
    for (start, end, path) in file_refs(text) {
        if let Ok(content) = std::fs::read_to_string(root.join(&path)) {
            expanded.push_str(&text[last..start]);
            expanded.push_str(&content);
            last = end;
        }
    }
    expanded.push_str(&text[last..]);
    expanded
}

/// The template with `$ARGUMENTS` and `$1`..`$9` replaced.
fn with_arguments(command: &CommandConfig, arguments: &str) -> String {
    let args: Vec<&str> = arguments.split_whitespace().collect();
    let mut text = command.template.replace("$ARGUMENTS", arguments);
    for i in 1..=9 {
        text = text.replace(&format!("${i}"), args.get(i - 1).copied().unwrap_or(""));
    }
    text
}

/// The `@path` references of the expanded template that resolve outside `root` (symlinks
/// followed). A project command may read only project files (T25-002).
pub(crate) fn outside_refs(command: &CommandConfig, arguments: &str, root: &Path) -> Vec<String> {
    file_refs(&with_arguments(command, arguments))
        .into_iter()
        .map(|(_, _, path)| path)
        .filter(|path| !hae_config::within(root, &root.join(path)))
        .collect()
}

async fn run_shell(command: &str, dir: &Path) -> Result<String, CoreError> {
    // shortcut: POSIX `sh` only; add `cmd /C` when Windows is supported.
    let mut cmd = hae_config::child::command("sh");
    for name in hae_tools::hidden_from_children() {
        cmd.env_remove(name);
    }
    cmd.env(hae_protocol::UNDER_SESSION, "1");
    cmd.arg("-c")
        .arg(command)
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut wrap = process_wrap::tokio::CommandWrap::from(cmd);
    // T54B: no controlling terminal (`hae_config::child`).
    #[cfg(unix)]
    wrap.wrap(hae_config::child::OwnGroup);
    let io = |source| CoreError::Io {
        path: dir.to_path_buf(),
        source,
    };
    let output = Box::into_pin(wrap.spawn().map_err(io)?.wait_with_output())
        .await
        .map_err(io)?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned())
}

/// `@path` tokens (at the start or after whitespace) as `(start, end, path)` byte ranges;
/// trailing punctuation is not part of the path.
pub(crate) fn file_refs(text: &str) -> Vec<(usize, usize, String)> {
    let mut refs = Vec::new();
    let mut prev_ws = true;
    for (i, c) in text.char_indices() {
        if c == '@' && prev_ws {
            let token = text[i + 1..]
                .split(char::is_whitespace)
                .next()
                .unwrap_or("")
                .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '"', '\'']);
            if !token.is_empty() {
                refs.push((i, i + 1 + token.len(), token.to_owned()));
            }
        }
        prev_ws = c.is_whitespace();
    }
    refs
}

/// User prompt `@file` references: the text is kept and each existing file is appended, but
/// none in `refused` (an outside path whose `external_directory` ask was rejected, T42-006).
pub(crate) fn expand_user_input(text: &str, cwd: &Path, refused: &[String]) -> String {
    let mut out = text.to_owned();
    for (_, _, path) in file_refs(text) {
        if refused.contains(&path) {
            continue;
        }
        let full = cwd.join(&path);
        if full.is_file()
            && let Ok(content) = std::fs::read_to_string(&full)
        {
            out.push_str(&format!("\n\n<file path=\"{path}\">\n{content}\n</file>"));
        }
    }
    out
}
