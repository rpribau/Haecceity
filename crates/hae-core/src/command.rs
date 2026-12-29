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
    // Opened once, a project link out of the project not followed (fix-T90); the engine itself
    // reads through the person's gate ([`expand_with`]).
    let read = |path: &str| {
        hae_config::opened::read_text_in(project_root, &project_root.join(path))
            .ok()
            .map(|(_, text)| text)
    };
    expand_with(command, arguments, project_root, &read).await
}

/// [`expand_command`] with each `@path` replaced by what `read` gives for it (T90-001: the engine
/// reads them before, through the same decision as the `read` tool); one it gives nothing for
/// stays as written.
pub(crate) async fn expand_with(
    command: &CommandConfig,
    arguments: &str,
    project_root: &Path,
    read: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Result<String, CoreError> {
    let text = with_arguments(&command.template, arguments);
    // A snippet is text and nothing else (D10): whatever path leads here, it runs no program.
    if command.snippet {
        return Ok(with_files(&text, read));
    }
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("!`") {
        let Some(len) = rest[start + 2..].find('`') else {
            break;
        };
        out.push_str(&with_files(&rest[..start], read));
        out.push_str(&run_shell(&rest[start + 2..start + 2 + len], project_root).await?);
        rest = &rest[start + 2 + len + 1..];
    }
    out.push_str(&with_files(rest, read));
    Ok(out)
}

/// `text` with each `@path` that `read` gives content for replaced by it.
fn with_files(text: &str, read: &(dyn Fn(&str) -> Option<String> + Sync)) -> String {
    let mut expanded = String::new();
    let mut last = 0;
    for (start, end, path) in file_refs(text) {
        if let Some(content) = read(&path) {
            expanded.push_str(&text[last..start]);
            expanded.push_str(&content);
            last = end;
        }
    }
    expanded.push_str(&text[last..]);
    expanded
}

/// The `@path` references of the expanded template (and the arguments), each once.
pub(crate) fn refs(command: &CommandConfig, arguments: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, _, path) in file_refs(&with_arguments(&command.template, arguments)) {
        if !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// The template with `$ARGUMENTS` and `$1`..`$9` replaced.
pub(crate) fn with_arguments(template: &str, arguments: &str) -> String {
    let args: Vec<&str> = arguments.split_whitespace().collect();
    let mut text = template.replace("$ARGUMENTS", arguments);
    for i in 1..=9 {
        text = text.replace(&format!("${i}"), args.get(i - 1).copied().unwrap_or(""));
    }
    text
}

/// The `@path` references of the expanded template that resolve outside `root` (symlinks
/// followed). A project command may read only project files (T25-002).
pub(crate) fn outside_refs(command: &CommandConfig, arguments: &str, root: &Path) -> Vec<String> {
    file_refs(&with_arguments(&command.template, arguments))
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
    let mut child = wrap.spawn().map_err(io)?;
    // T114: a cancelled expansion takes what it started with it.
    #[cfg(unix)]
    let mut running = hae_config::tree::Running::new(child.id());
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;
        running.output(child.stdout().as_ref().map(AsFd::as_fd));
        running.output(child.stderr().as_ref().map(AsFd::as_fd));
    }
    let output = Box::into_pin(child.wait_with_output()).await.map_err(io)?;
    // It ended by itself: what it left is left, as before, and ends with `hae`.
    #[cfg(unix)]
    if let Some(left) = running.ended() {
        hae_config::tree::keep(left, None);
    }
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
