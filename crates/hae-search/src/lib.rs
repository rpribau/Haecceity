//! `hae-search`: the self-hosted server (docs/design/WEB-ENGINE.md §3.13; WE11). A library so the API tests run
//! the server in-process; `main.rs` is the command line.

pub mod api;
pub mod config;
pub mod keys;
