//! The 0.3.1 Team place before there is a team (docs/design/V0.3.1.md §12, TS0). It draws with the design mock's
//! own system, so its code lives in a child module of `design_mock.rs` (`team_mock/steps.rs`).
//!
//!   cargo run -p hae-tui --example team_mock
//!   cargo run -p hae-tui --example team_mock -- --write docs/design/tui-mock

#[path = "../design_mock.rs"]
#[allow(dead_code)]
mod design;

fn main() -> std::io::Result<()> {
    design::team::main()
}
