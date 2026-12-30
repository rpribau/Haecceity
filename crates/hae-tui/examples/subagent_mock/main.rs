//! Subagents in the terminal (docs/design/SUBAGENTS.md §8.3, package SA7a). It draws with the design mock's own
//! system, so its code lives in a child module of `design_mock.rs` (`subagent_mock/steps.rs`).
//!
//!   cargo run -p hae-tui --example subagent_mock
//!   cargo run -p hae-tui --example subagent_mock -- --write docs/design/tui-mock

#[path = "../design_mock.rs"]
#[allow(dead_code)]
mod design;

fn main() -> std::io::Result<()> {
    design::subagent::main()
}
