//! The web app's own commands (UI.md §6.6): the TUI's frontend commands, offered on the `ui`
//! surface, run by the page. Passed to the engine as `EngineDeps.commands` (through the host) so
//! `/help` lists them and files cannot take their names. `/exit` and `/quit` are hidden: a tab is
//! closed, not quit.

use hae_protocol::commands::{Busy, CommandDef, Group, Run, Surfaces};

const WEB: CommandDef = CommandDef {
    run: Run::Frontend,
    surfaces: Surfaces {
        tui: false,
        headless: false,
        ui: true,
    },
    ..CommandDef::DEFAULT
};

const COMMANDS: &[CommandDef] = &[
    CommandDef {
        name: "agent",
        summary: "switch to another agent",
        group: Group::Session,
        args: "[name]",
        takes_args: true,
        ..WEB
    },
    // AT6: hidden, as `steer`: the page offers its own row where the host takes attachments (AT5b)
    CommandDef {
        name: "attach",
        summary: "add to the next message",
        group: Group::Session,
        args: "[path or address]",
        takes_args: true,
        busy: Busy::Now,
        hidden: true,
        ..WEB
    },
    CommandDef {
        name: "compact",
        summary: "summarise the session now",
        group: Group::Context,
        args: "[focus]",
        ..WEB
    },
    CommandDef {
        name: "copy",
        summary: "copy an answer, or its last code block",
        group: Group::Session,
        args: "[<n> | code]",
        busy: Busy::Now,
        ..WEB
    },
    CommandDef {
        name: "exit",
        summary: "close the tab to leave",
        group: Group::Session,
        hidden: true,
        ..WEB
    },
    CommandDef {
        name: "mcp",
        summary: "MCP servers: their approval, the list, reconnect, enable or disable one",
        group: Group::Extensions,
        args: "[reconnect|enable|disable <server>]",
        busy: Busy::Now,
        hidden: true,
        ..WEB
    },
    CommandDef {
        name: "model",
        aliases: &["models"],
        summary: "choose the model and thinking level (also /models)",
        group: Group::Model,
        args: "[id]",
        ..WEB
    },
    CommandDef {
        name: "queue",
        summary: "list the prompts waiting for the running turn",
        group: Group::Session,
        busy: Busy::Now,
        hidden: true,
        ..WEB
    },
    CommandDef {
        name: "quit",
        summary: "close the tab to leave",
        group: Group::Session,
        hidden: true,
        ..WEB
    },
    CommandDef {
        name: "skills",
        summary: "skills: their approval, the list, info <name>, reload",
        args: "[list|info <name>|reload]",
        group: Group::Extensions,
        busy: Busy::Now,
        hidden: true,
        ..WEB
    },
    CommandDef {
        name: "steer",
        summary: "stop what is running and follow this now",
        group: Group::Session,
        args: "<text>",
        takes_args: true,
        busy: Busy::Now,
        hidden: true,
        ..WEB
    },
    CommandDef {
        name: "stop",
        summary: "interrupt the running turn",
        group: Group::Session,
        busy: Busy::Now,
        hidden: true,
        ..WEB
    },
    CommandDef {
        name: "thinking",
        summary: "show or hide reasoning blocks",
        group: Group::Ui,
        ..WEB
    },
    CommandDef {
        name: "trust",
        summary: "review and approve the project's code (servers, hooks, commands)",
        group: Group::Extensions,
        busy: Busy::Now,
        hidden: true,
        ..WEB
    },
];

/// The web app's frontend commands, sorted by name.
pub fn web_commands() -> Vec<CommandDef> {
    COMMANDS.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorted_unique_frontend_and_on_the_ui_surface_only() {
        let names: Vec<&str> = COMMANDS.iter().map(|c| c.name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(names, sorted);
        for c in COMMANDS {
            assert_eq!(c.run, Run::Frontend, "{}", c.name);
            assert!(
                c.surfaces.ui && !c.surfaces.tui && !c.surfaces.headless,
                "{}",
                c.name
            );
        }
    }
}
