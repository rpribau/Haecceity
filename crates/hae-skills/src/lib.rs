//! The skills store (research `docs/research/hermes-agent.md` §2.5, §3.3, package SK5; trust design
//! `docs/design/TRUST-WITHOUT-CODE.md` §4.7): `hae skills install|list|inspect|check|update|
//! uninstall|search`. A fetched skill is untrusted text that may carry scripts: it is checked in
//! memory ([`bundle`]), written to a quarantine folder, checked by the real loader, then moved
//! into `<data_dir>/skills-hub/<name>/` with its provenance in `lock.json`. Nothing from it runs,
//! and the loader does not offer it to the model: approval is the trust package TR4's.

pub mod bundle;
pub mod cli;
pub mod fetch;
pub mod scan;
pub mod source;
pub mod store;

#[cfg(test)]
mod tests;

pub use cli::{SkillsCommand, run};
pub use scan::{Level, Scan, scan_dir, scan_files};
pub use store::{LockEntry, STORE_DIR, Store};
