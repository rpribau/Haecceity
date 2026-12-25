//! T54-016, T54-022: a `bash` command that runs a file the edit tools wrote without an ask (in
//! `accept-edits` an edit inside the project is allowed) is not an ordinary command: its ask says
//! so, in the product's own words, and shows what runs. Every such file is read for a person-only
//! verb whatever the command names (a sourced file, a 7th test file); the ask shows the head of
//! the files the command names, or of each one when a build or test tool names none; what the
//! note cannot show (a cut line, more lines, a file too large, the files a script may source) it
//! says in words; and a line that names a person-only verb is the reason of a forced ask.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Programs that run files of the project.
const TOOLS: &[&str] = &[
    "sh", "bash", "zsh", "dash", "ksh", "source", "make", "gmake", "just", "npm", "npx", "yarn",
    "pnpm", "bun", "node", "deno", "cargo", "python", "python3", "pip", "pytest", "ruby", "perl",
    "php", "go", "gradle", "mvn", "ant", "cmake", "ninja", "tox", "rake",
];

/// How much of a file the ask shows, how many lines in all, and the most it reads to look for a
/// person-only verb.
const HEAD_LINES: usize = 12;
const TOTAL_LINES: usize = 60;
const CUT: usize = 200;
const MAX_READ: u64 = 64 * 1024;
const LISTED: usize = 20;

/// When this process first looked: a file written before it is an earlier session's.
static STARTED: std::sync::OnceLock<SystemTime> = std::sync::OnceLock::new();

/// Called when the engine's permission manager is made, before any edit.
pub(crate) fn mark_start() {
    STARTED.get_or_init(SystemTime::now);
}

pub(crate) struct Note {
    /// For the ask's metadata (`written`): shown to the person as the engine's own words.
    pub text: String,
    /// Lines of the files that name a person-only verb ([`crate::permission::PERSON_VERBS`]),
    /// each as `# <file>: <line>`: added to the ask's patterns so the ask is the forced one a
    /// direct spelling raises.
    pub verbs: Vec<String>,
    /// Why the ask is asked, when it is the forced one: the lines that name the verb.
    pub reason: Option<String>,
}

/// The note for a command with `words` (quotes dropped), read from `bases`, when it runs a file of
/// `files`, or a tool that may, `None` otherwise.
pub(crate) fn note(
    files: &[(PathBuf, SystemTime)],
    words: &[String],
    bases: &[PathBuf],
    root: &Path,
) -> Option<Note> {
    let same = |word: &str, path: &Path| {
        bases.iter().any(|b| {
            let at = b.join(word);
            at == path || at.canonicalize().is_ok_and(|real| real == path)
        })
    };
    let (named, other): (Vec<_>, Vec<_>) = files
        .iter()
        .partition(|(p, _)| words.iter().any(|w| same(w, p)));
    let tool = words.iter().any(|w| {
        w.starts_with("./")
            || w.starts_with("../")
            || TOOLS.contains(&w.rsplit('/').next().unwrap_or(w))
    });
    if named.is_empty() && !tool {
        return None;
    }
    let ran = !named.is_empty();
    let label = |p: &Path| p.strip_prefix(root).unwrap_or(p).display().to_string();
    let age = |at: &SystemTime| {
        let secs = at.elapsed().map_or(0, |d| d.as_secs());
        match secs {
            0..60 => "just now".to_owned(),
            60..3600 => format!("{} min ago", secs / 60),
            3600..172_800 => format!("{} h ago", secs / 3600),
            _ => format!("{} days ago", secs / 86_400),
        }
    };
    let (mut text, mut verbs, mut reasons) = (String::new(), Vec::new(), Vec::new());
    let mut budget = TOTAL_LINES;
    let mut unshown = Vec::new();
    // The named files first, then the others (a tool that names none runs any of them).
    for (shown, (path, at)) in named
        .iter()
        .map(|f| (true, *f))
        .chain(other.iter().map(|f| (!ran, *f)))
    {
        let name = label(path);
        let size = std::fs::metadata(path).map_or(0, |m| m.len());
        // T90-002: read through what was opened; a link out of the project, or to a place the
        // model may not read, is not shown.
        let body = hae_config::opened::read_in(root, path)
            .ok()
            .filter(|(real, _)| !crate::run::no_read_place(real, root))
            .map(|(_, b)| {
                String::from_utf8_lossy(&b[..b.len().min(MAX_READ as usize)]).into_owned()
            });
        let mut head = String::new();
        let show = shown && budget > 0;
        if show {
            head.push_str(&format!(
                "{} wrote {name} without asking you ({}); {}\n",
                if *at >= *STARTED.get_or_init(SystemTime::now) {
                    "this session"
                } else {
                    "an earlier session"
                },
                age(at),
                if ran {
                    "this command runs it:"
                } else {
                    "a build or test tool may run it:"
                }
            ));
        }
        if size > MAX_READ {
            let line = format!(
                "{name} is {} KiB: only its first 64 KiB is read for a person-only command, and none of it is shown; read it before you allow this",
                size / 1024
            );
            if show {
                head.push_str(&format!("  | ({line})\n"));
            } else {
                unshown.push(line);
            }
        } else if show && let Some(body) = &body {
            let lines: Vec<&str> = body.lines().collect();
            for line in lines.iter().take(HEAD_LINES.min(budget)) {
                let cut = line.chars().count() > CUT;
                head.push_str(&format!(
                    "  | {}{}\n",
                    line.chars().take(CUT).collect::<String>(),
                    if cut {
                        format!(
                            " … (line cut at {CUT} of {} characters)",
                            line.chars().count()
                        )
                    } else {
                        String::new()
                    }
                ));
            }
            let did = lines.len().min(HEAD_LINES).min(budget);
            budget -= did;
            if lines.len() > did {
                head.push_str(&format!(
                    "  | … ({} more lines not shown)\n",
                    lines.len() - did
                ));
            }
        } else if show {
            head.push_str("  | (not text: not shown)\n");
        }
        if !show && size <= MAX_READ {
            unshown.push(name.clone());
        }
        text.push_str(&head);
        for (at, line) in body.iter().flat_map(|b| b.lines().enumerate()) {
            if crate::permission::script_line_names_person_verb(line) && verbs.len() < 12 {
                // The words as the shell reads them follow the line, so the ask is the forced one
                // (`k''ey remove` reads as `key remove`).
                let read = crate::gate_words::plain(line).join(" ");
                verbs.push(format!("# {name}: {} [{read}]", line.trim()));
                reasons.push(format!(
                    "{name}:{} names a person-only command: {}",
                    at + 1,
                    line.trim().chars().take(CUT).collect::<String>()
                ));
            }
        }
    }
    if !unshown.is_empty() {
        let names: Vec<&str> = unshown.iter().map(String::as_str).take(LISTED).collect();
        text.push_str(&format!(
            "\nnot shown here ({}): {}{}; a script can source or include them, so each was read for a person-only command, and the command's own text is what runs\n",
            unshown.len(),
            names.join(", "),
            if unshown.len() > LISTED {
                format!(", and {} more", unshown.len() - LISTED)
            } else {
                String::new()
            }
        ));
    }
    Some(Note {
        text: text.trim_end().to_owned(),
        reason: (!reasons.is_empty()).then(|| {
            format!(
                "a file this session wrote without asking you names a command only you may run: {}",
                reasons.join("; ")
            )
        }),
        verbs,
    })
}
