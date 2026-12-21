//! UI.md §6.6: the web commands cover the TUI's frontend commands but `exit`/`quit` (which are
//! hidden on the web), and their names are written to `ui/tests/web-commands.json` for the web
//! app's own check (`HAE_UPDATE_SCHEMA=1` rewrites it).

use std::path::PathBuf;

#[test]
fn web_commands_cover_the_tuis_frontend_commands() {
    let web: Vec<&str> = hae_serve::web_commands().iter().map(|d| d.name).collect();
    for tui in hae_tui::builtin_commands() {
        assert!(web.contains(&tui.name), "/{} has no web command", tui.name);
    }
    for d in hae_serve::web_commands() {
        if d.name == "exit" || d.name == "quit" {
            assert!(d.hidden, "/{} is hidden on the web", d.name);
        }
    }
}

#[test]
fn the_golden_list_of_web_commands_is_current() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ui/tests/web-commands.json");
    let names: Vec<&str> = hae_serve::web_commands().iter().map(|d| d.name).collect();
    let text = format!("{}\n", serde_json::to_string_pretty(&names).unwrap());
    if std::env::var_os("HAE_UPDATE_SCHEMA").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap_or_default(),
        text,
        "stale {}: run HAE_UPDATE_SCHEMA=1 cargo test -p hae-serve --test web_commands",
        path.display()
    );
}
