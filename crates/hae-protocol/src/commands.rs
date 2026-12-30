//! The slash-command vocabulary every surface shares (TUI, `hae run`, a future UI): what a
//! built-in command is ([`CommandDef`]), how a typed `/name args` is read ([`parse_slash`],
//! [`normalize`], [`find`]) and the unknown-command text ([`unknown_message`]). The commands
//! themselves live next to their handlers: `hae-core/src/commands/` (the engine answers)
//! and `hae-tui/src/commands/` (only the screen can do it). Recipe:
//! `docs/design/notes/CMD-P0.md`.

use schemars::JsonSchema;
use serde::Serialize;

/// One built-in slash command: data only. Write a new one as
/// `CommandDef { name: "x", summary: "…", ..CommandDef::DEFAULT }` so a field added later does not
/// touch it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CommandDef {
    /// Typed after `/`; lower case, words joined with `-`.
    pub name: &'static str,
    /// Other names that run it (`/models` for `/model`); not listed in the popup.
    pub aliases: &'static [&'static str],
    /// One line for the popup and `/help`.
    pub summary: &'static str,
    pub group: Group,
    /// Shown after the name in `/help` (`[id]`, `<name>`); empty when it takes none.
    pub args: &'static str,
    /// Enter in the popup completes `/name ` instead of running it.
    pub takes_args: bool,
    pub class: Class,
    pub run: Run,
    pub surfaces: Surfaces,
    pub busy: Busy,
    /// Not in the popup or `/help`; still runs when typed.
    pub hidden: bool,
}

impl CommandDef {
    /// An engine-answered info command on every surface, waiting for a running turn.
    pub const DEFAULT: Self = Self {
        name: "",
        aliases: &[],
        summary: "",
        group: Group::Session,
        args: "",
        takes_args: false,
        class: Class::Control,
        run: Run::Engine,
        surfaces: Surfaces::ALL,
        busy: Busy::Wait,
        hidden: false,
    };

    /// `name` (any case, `_` for `-`) is this command's name or one of its aliases.
    pub fn answers_to(&self, name: &str) -> bool {
        let name = normalize(name);
        self.name == name || self.aliases.contains(&name.as_str())
    }
}

/// `/help` sections, in this order.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize, JsonSchema,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Session,
    Context,
    Model,
    Modes,
    Memory,
    Extensions,
    Config,
    Review,
    Diagnostics,
    Usage,
    Ui,
}

/// Who may replace a built-in with a command file of the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Nobody: a file of that name is ignored (with a warning).
    Control,
    /// A user (global) command file replaces it; a project file never does.
    Prompt,
}

/// Where a command is carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Run {
    /// `Op::Command`; the engine answers with one `AgentEvent::CommandReply`.
    Engine,
    /// The front end does it alone (picker, screen toggles, quit).
    Frontend,
    /// `Op::RunCommand`: it becomes a model turn.
    Turn,
}

/// The surfaces that offer a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Surfaces {
    pub tui: bool,
    pub headless: bool,
    pub ui: bool,
}

impl Surfaces {
    pub const ALL: Self = Self {
        tui: true,
        headless: true,
        ui: true,
    };
    pub const TUI: Self = Self {
        tui: true,
        headless: false,
        ui: false,
    };
}

/// What happens when it is sent while a turn runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Busy {
    /// Answered at once (info commands).
    Now,
    /// Not taken while a turn runs: the TUI leaves it in the editor.
    Wait,
}

/// The text of `AgentEvent::CommandReply`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, JsonSchema,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ReplyFormat {
    #[default]
    Plain,
    Markdown,
}

/// Lower case, `_` read as `-`.
pub fn normalize(name: &str) -> String {
    name.to_lowercase().replace('_', "-")
}

/// `/name args` → `(name, args)`, args trimmed. `None` for text that is not a command: no leading
/// `/`, an empty name, or a name with another `/` (a path such as `/usr/bin/x`).
pub fn parse_slash(text: &str) -> Option<(&str, &str)> {
    let rest = text.trim().strip_prefix('/')?;
    let (name, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    (!name.is_empty() && !name.contains('/')).then(|| (name, args.trim()))
}

/// The built-in `name` answers to, by name or alias.
pub fn find<'a>(defs: &'a [CommandDef], name: &str) -> Option<&'a CommandDef> {
    defs.iter().find(|d| d.answers_to(name))
}

/// Built-ins whose screens decide trust (design §9): no project item may even start like them.
pub const RESERVED_PREFIXES: &[&str] = &["trust", "mcp", "skills"];

/// The built-in a project-supplied name would stand in for (T42-009), compared on its
/// letters and digits only (case, `-`, `_`, punctuation, invisible and format characters
/// ignored): the same skeleton as a built-in's name or alias, or a skeleton that starts with
/// one of [`RESERVED_PREFIXES`] (`trust_`, `trust\u{200b}`, `mcp-`, `skillsx`).
pub fn shadowed<'a>(defs: &'a [CommandDef], name: &str) -> Option<&'a CommandDef> {
    let skeleton = |n: &str| -> String {
        n.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let typed = skeleton(name);
    defs.iter().find(|d| {
        std::iter::once(d.name)
            .chain(d.aliases.iter().copied())
            .any(|n| {
                let n = skeleton(n);
                n == typed || (RESERVED_PREFIXES.contains(&d.name) && typed.starts_with(&n))
            })
    })
}

/// Up to three of `names` close to `typed`: the ones it starts or that start with it, then the
/// ones at most two edits away.
pub fn suggest<'a>(names: impl IntoIterator<Item = &'a str>, typed: &str) -> Vec<String> {
    let typed = normalize(typed);
    let mut scored: Vec<(usize, &str)> = names
        .into_iter()
        .filter_map(|name| {
            let n = normalize(name);
            if n.starts_with(&typed) || typed.starts_with(&n) {
                Some((0, name))
            } else {
                let d = distance(&n, &typed);
                (d <= 2).then_some((d, name))
            }
        })
        .collect();
    scored.sort();
    scored.dedup_by(|a, b| a.1 == b.1);
    scored
        .into_iter()
        .take(3)
        .map(|(_, n)| n.to_owned())
        .collect()
}

/// `unknown command /x`, plus `; did you mean /a, /b?` when [`suggest`] finds names.
pub fn unknown_message(typed: &str, suggestions: &[String]) -> String {
    let mut text = format!("unknown command /{typed}");
    if !suggestions.is_empty() {
        let names: Vec<String> = suggestions.iter().map(|s| format!("/{s}")).collect();
        text.push_str(&format!("; did you mean {}?", names.join(", ")));
    }
    text.push_str(" (/help lists the commands)");
    text
}

/// Levenshtein distance over chars.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (prev + usize::from(ca != *cb))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// T74-001: a `Busy::Wait` command (by its canonical name) in a form the router may answer while a
/// turn runs, because a page or the terminal asks for it then: it reads, or (`/config set`, the
/// Settings Save button) writes your config file only, which this chat does not read again.
pub fn reads_only(name: &str, args: &str) -> bool {
    let mut words = args.split_whitespace();
    match name {
        "config" => matches!(words.next(), None | Some("set")),
        "memory" => matches!(words.next(), None | Some("pending")),
        // MP2: the `@server:` list is asked from memory, also while a turn runs.
        "mcp" => matches!(words.next(), None | Some("list" | "resources")),
        // SK5: `reload` changes what the running turn reads, so it waits.
        "skills" => words.next() != Some("reload"),
        // T78-001: the Team place's reads.
        "team" => matches!(
            (words.next(), words.next()),
            (None | Some("status"), _) | (Some("triage"), None)
        ),
        "kanban" => true,
        "ontology" => words.next().is_none(),
        _ => false,
    }
}

/// T93-003: the writes of the Team place (by canonical name), which the router answers on their own
/// thread, on a copy of the context, beside a running turn. What each touches is locked: the team
/// clone (git) and store, the knowledge store (`/card <n>`, `--from`, publish) and the notes file
/// (`--from`). Its reads are [`reads_only`]; `team share` reads the chat and is no action of the
/// place.
pub fn beside(name: &str, args: &str) -> bool {
    let mut words = args.split_whitespace();
    match name {
        "card" | "directive" => true,
        // AT3b: a folder's card asks the store and the disk; `find` only the engine's memory.
        "attach" => words.next() == Some("folder"),
        // CB4: a stop waits for the command to end, and Esc must not wait for it.
        "tasks" => words.next() == Some("stop"),
        "ontology" => words.next().is_some(),
        "team" => match words.next() {
            Some("triage") => words.next().is_some(),
            // Every other verb, so that a mistyped one gets its usage line now (T108-008).
            Some(verb) => !matches!(verb, "share" | "status"),
            None => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: CommandDef = CommandDef {
        name: "model",
        aliases: &["models"],
        ..CommandDef::DEFAULT
    };

    #[test]
    fn parses_names_and_skips_paths() {
        assert_eq!(parse_slash("/model  x y "), Some(("model", "x y")));
        assert_eq!(parse_slash("/help"), Some(("help", "")));
        assert_eq!(parse_slash("/usr/bin/x run"), None);
        assert_eq!(parse_slash("/ x"), None);
        assert_eq!(parse_slash("hi /x"), None);
    }

    #[test]
    fn names_match_aliases_case_and_underscores() {
        assert!(MODEL.answers_to("Models"));
        assert!(MODEL.answers_to("MODEL"));
        let defs = [CommandDef {
            name: "security-review",
            ..CommandDef::DEFAULT
        }];
        assert!(find(&defs, "security_review").is_some());
        assert!(find(&defs, "security").is_none());
    }

    #[test]
    fn suggestions_prefer_prefixes_then_close_names() {
        let names = ["model", "compact", "exit", "help", "version"];
        assert_eq!(suggest(names, "mod"), ["model"]);
        assert_eq!(suggest(names, "modle"), ["model"]);
        assert_eq!(suggest(names, "verison"), ["version"]);
        assert!(suggest(names, "zzzzzz").is_empty());
        assert_eq!(
            unknown_message("modle", &suggest(names, "modle")),
            "unknown command /modle; did you mean /model? (/help lists the commands)"
        );
    }

    #[test]
    fn look_alikes_of_built_ins_are_shadowed() {
        const D: CommandDef = CommandDef::DEFAULT;
        let defs = [
            CommandDef { name: "trust", ..D },
            CommandDef { name: "mcp", ..D },
            CommandDef {
                name: "skills",
                ..D
            },
            CommandDef {
                name: "review",
                ..D
            },
            CommandDef {
                name: "help",
                aliases: &["h"],
                ..D
            },
        ];
        let hit = |n: &str| shadowed(&defs, n).map(|d| d.name);
        for (name, want) in [
            ("trust_", "trust"),
            ("Trust-", "trust"),
            ("trust\u{200b}", "trust"),
            ("tr-ust", "trust"),
            ("trustx", "trust"),
            ("mcp-", "mcp"),
            ("MCP_servers", "mcp"),
            ("skills_", "skills"),
            ("re_view", "review"),
            ("Review", "review"),
            ("H", "help"),
        ] {
            assert_eq!(hit(name), Some(want), "{name:?}");
        }
        // a longer name only collides with the reserved screens
        for name in ["review-pr", "helpers", "trus", "m", "notes"] {
            assert_eq!(hit(name), None, "{name:?}");
        }
    }
}
