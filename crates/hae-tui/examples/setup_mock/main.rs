//! The 0.3.1 set-up mock (docs/design/V0.3.1.md §5.2, FR0). It draws with the design mock's own
//! system, so its code lives in a child module of `design_mock.rs` (`setup_mock/steps.rs`).
//!
//!   cargo run -p hae-tui --example setup_mock
//!   cargo run -p hae-tui --example setup_mock -- --write docs/design/tui-mock

#[path = "../design_mock.rs"]
#[allow(dead_code)]
mod design;

fn main() -> std::io::Result<()> {
    design::setup::main()
}
