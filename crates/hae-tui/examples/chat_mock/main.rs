//! Chats in the knowledge core, in the terminal (docs/design/CHATS-IN-ONTOLOGY.md, CH0). It draws with the design
//! mock's own system, so its code lives in a child module of `design_mock.rs` (`chat_mock/steps.rs`).
//!
//!   cargo run -p hae-tui --example chat_mock
//!   cargo run -p hae-tui --example chat_mock -- --write docs/design/tui-mock

#[path = "../design_mock.rs"]
#[allow(dead_code)]
mod design;

fn main() -> std::io::Result<()> {
    design::chat::main()
}
