//! `/version`: the version of hae and of the contracts it speaks.

use hae_protocol::commands::{Busy, CommandDef, Group};

use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "version",
        summary: "show the hae version and its contract versions",
        group: Group::Diagnostics,
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

/// The contract versions, as `hae --version` prints them after the first line.
pub fn version_lines() -> String {
    format!(
        "event protocol {}, config schema {}, session format {}\ntrace format {}",
        hae_protocol::PROTOCOL_VERSION,
        hae_config::CONFIG_SCHEMA_VERSION,
        crate::SESSION_FORMAT_VERSION,
        crate::TRACE_FORMAT_VERSION
    )
}

fn run(_: &CommandCtx, _: &str) -> Result<Reply, String> {
    Ok(Reply::plain(format!(
        "hae {}\n{}",
        env!("CARGO_PKG_VERSION"),
        version_lines()
    )))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{ctx, reply};

    #[test]
    fn prints_the_versions() {
        let (text, error) = reply(&ctx(), "/version");
        assert!(!error);
        assert!(text.starts_with(&format!("hae {}\n", env!("CARGO_PKG_VERSION"))));
        assert!(text.contains(&format!(
            "event protocol {}",
            hae_protocol::PROTOCOL_VERSION
        )));
    }
}
