//! "Did you mean …?" on a missing path whose trailing components exist under the cwd.
mod common;

use std::sync::Arc;

use common::Fixture;
use futures::future::BoxFuture;
use hae_tools::builtin::{BashTool, EditTool, GlobTool, ReadTool};
use hae_tools::{PermissionAsk, PermissionGate, Tool, ToolError};
use serde_json::json;

async fn failed(fx: &Fixture, tool: &dyn Tool, args: serde_json::Value) -> String {
    match fx.run(tool, args).await.unwrap_err() {
        ToolError::Failed(msg) => msg,
        err => panic!("{err:?}"),
    }
}

#[tokio::test]
async fn mangled_prefix_gets_the_unique_trailing_match() {
    let fx = Fixture::new();
    let ledger = fx.write("src/ledger.c", "int x;\n");
    fx.write("lib/ledger.c", "");
    let mangled = fx.tmp.path().join("project_T/src/ledger.c");
    let hint = format!("\n\nDid you mean `{}`?", ledger.display());

    let msg = failed(&fx, &ReadTool, json!({"filePath": mangled})).await;
    assert_eq!(msg, format!("File not found: {}{hint}", mangled.display()));
    let msg = failed(
        &fx,
        &EditTool,
        json!({"filePath": mangled, "oldString": "x", "newString": "y"}),
    )
    .await;
    assert_eq!(msg, format!("File {} not found{hint}", mangled.display()));

    fx.write("src/core/a.c", "");
    let workdir = fx.tmp.path().join("project_T/src/core");
    let msg = failed(
        &fx,
        &BashTool,
        json!({"command": "pwd", "workdir": workdir}),
    )
    .await;
    assert_eq!(
        msg,
        format!(
            "workdir is not a directory: {}\n\nDid you mean `{}`?",
            workdir.display(),
            fx.path("src/core").display()
        )
    );
    let msg = failed(&fx, &GlobTool, json!({"pattern": "*", "path": workdir})).await;
    assert!(
        msg.ends_with(&format!("`{}`?", fx.path("src/core").display())),
        "{msg}"
    );
}

#[tokio::test]
async fn bare_name_matches_only_when_unique() {
    let fx = Fixture::new();
    let quote = fx.write("shipping/quote.py", "");
    let msg = failed(&fx, &ReadTool, json!({"filePath": "quote.py"})).await;
    assert!(
        msg.ends_with(&format!("Did you mean `{}`?", quote.display())),
        "{msg}"
    );
    fx.write("billing/quote.py", "");
    let msg = failed(&fx, &ReadTool, json!({"filePath": "quote.py"})).await;
    assert_eq!(
        msg,
        format!("File not found: {}", fx.path("quote.py").display())
    );
}

#[tokio::test]
async fn two_candidates_are_both_listed() {
    let fx = Fixture::new();
    let a = fx.write("a/src/x.c", "");
    let b = fx.write("b/src/x.c", "");
    let msg = failed(&fx, &ReadTool, json!({"filePath": "wrong/src/x.c"})).await;
    assert!(
        msg.ends_with(&format!(
            "\n\nDid you mean one of these?\n`{}`\n`{}`",
            a.display(),
            b.display()
        )),
        "{msg}"
    );
}

#[tokio::test]
async fn no_or_too_many_candidates_keep_the_old_message() {
    let fx = Fixture::new();
    fx.write("src/other.c", "");
    let missing = fx.path("wrong/src/x.c");
    let msg = failed(&fx, &ReadTool, json!({"filePath": "wrong/src/x.c"})).await;
    assert_eq!(msg, format!("File not found: {}", missing.display()));
    for dir in ["a", "b", "c", "d"] {
        fx.write(&format!("{dir}/src/x.c"), "");
    }
    let msg = failed(&fx, &ReadTool, json!({"filePath": "wrong/src/x.c"})).await;
    assert_eq!(msg, format!("File not found: {}", missing.display()));
}

#[tokio::test]
async fn ignored_candidates_are_not_suggested() {
    let fx = Fixture::new();
    fx.write(".gitignore", "build/\n");
    fx.write("build/src/x.c", "");
    fx.write(".hidden/src/x.c", "");
    let msg = failed(&fx, &ReadTool, json!({"filePath": "wrong/src/x.c"})).await;
    assert_eq!(
        msg,
        format!("File not found: {}", fx.path("wrong/src/x.c").display())
    );
}

/// Denies `read` asks with a pattern ending in `secret/src/x.c`.
struct DenySecret;

impl PermissionGate for DenySecret {
    fn ask(&self, request: PermissionAsk) -> BoxFuture<'_, Result<(), ToolError>> {
        let hit = request
            .patterns
            .iter()
            .find(|p| p.ends_with("secret/src/x.c"))
            .cloned();
        Box::pin(async move {
            match hit {
                Some(pattern) => Err(ToolError::PermissionDenied {
                    permission: request.permission,
                    pattern,
                }),
                None => Ok(()),
            }
        })
    }
}

#[tokio::test]
async fn read_denied_candidates_are_not_suggested() {
    let mut fx = Fixture::new();
    fx.ctx.permissions = Arc::new(DenySecret);
    let open = fx.write("open/src/x.c", "");
    fx.write("secret/src/x.c", "");
    let msg = failed(&fx, &ReadTool, json!({"filePath": "wrong/src/x.c"})).await;
    assert!(!msg.contains("secret"), "{msg}");
    assert!(
        msg.ends_with(&format!("Did you mean `{}`?", open.display())),
        "{msg}"
    );
}
