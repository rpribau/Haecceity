//! fix-T89 (T89-001, T89-002): every built-in tool that reads content or lists a folder judges the
//! object it opened and reads or lists only through it; a link swapped while an ask is open
//! changes nothing.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use hae_protocol::keys;
use hae_tools::builtin::{GlobTool, GrepTool, ListTool, ReadTool};
use hae_tools::{
    OutputLimits, PermissionAsk, PermissionGate, Tool, ToolContext, ToolError, ToolOutput,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;

const SECRET: &str = "T89-SECRET-0000";

/// Allows every ask; at the first ask of `when` it points `link` at `to`.
struct SwapGate {
    when: &'static str,
    swap: Mutex<Option<(PathBuf, PathBuf)>>,
    asks: Mutex<Vec<PermissionAsk>>,
}

impl PermissionGate for SwapGate {
    fn ask(&self, request: PermissionAsk) -> BoxFuture<'_, Result<(), ToolError>> {
        if request.permission == self.when
            && let Some((link, to)) = self.swap.lock().unwrap().take()
        {
            std::fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(to, link).unwrap();
        }
        self.asks.lock().unwrap().push(request);
        Box::pin(async { Ok(()) })
    }
}

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    /// Outside the project: stands for a no-read row.
    secret: PathBuf,
}

impl Fx {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let root = base.join("project");
        let secret = base.join("secret");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&secret).unwrap();
        std::fs::write(secret.join("keys.json"), format!("{SECRET}\n")).unwrap();
        Self {
            _tmp: tmp,
            root,
            secret,
        }
    }

    async fn run(
        &self,
        tool: &dyn Tool,
        args: serde_json::Value,
        when: &'static str,
        link: &Path,
        to: &Path,
    ) -> (Result<ToolOutput, ToolError>, Vec<PermissionAsk>) {
        let gate = Arc::new(SwapGate {
            when,
            swap: Mutex::new(Some((link.to_owned(), to.to_owned()))),
            asks: Mutex::default(),
        });
        let ctx = ToolContext {
            session_id: "ses_t89".into(),
            call_id: "call_1".into(),
            project_root: self.root.clone(),
            cwd: self.root.clone(),
            no_project: false,
            cancel: CancellationToken::new(),
            permissions: gate.clone(),
            todos: Arc::default(),
            limits: OutputLimits::default(),
            spill_dir: self.root.join("spill"),
        };
        let out = tool.execute(args, ctx).await;
        let asks = gate.asks.lock().unwrap().clone();
        (out, asks)
    }
}

fn said(out: &Result<ToolOutput, ToolError>) -> String {
    match out {
        Ok(o) => format!("{}\n{}", o.output, o.metadata),
        Err(e) => e.to_string(),
    }
}

/// T89-001: a fifo, and a file nobody may open, are asked and then refused with a reason; the
/// link pointed at the secret during the ask is never followed.
#[tokio::test]
async fn read_of_what_cannot_be_opened_is_refused_and_the_swap_is_not_followed() {
    for shape in ["fifo", "mode 000"] {
        let fx = Fx::new();
        let target = fx.root.join("shape");
        if shape == "fifo" {
            nix::unistd::mkfifo(&target, nix::sys::stat::Mode::from_bits_truncate(0o600)).unwrap();
        } else {
            std::fs::write(&target, "x").unwrap();
            std::fs::set_permissions(&target, std::os::unix::fs::PermissionsExt::from_mode(0o000))
                .unwrap();
        }
        let link = fx.root.join("x.env");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let (out, asks) = fx
            .run(
                &ReadTool,
                json!({"filePath": link}),
                keys::READ,
                &link,
                &fx.secret.join("keys.json"),
            )
            .await;
        let text = said(&out);
        assert!(!text.contains(SECRET), "{shape}: {text}");
        assert!(out.is_err(), "{shape}: {text}");
        if shape == "fifo" || std::fs::File::open(&target).is_err() {
            assert!(text.contains("Cannot read"), "{shape}: {text}");
        }
        assert!(asks.iter().any(|a| a.permission == keys::READ), "{shape}");
    }
}

/// T89-001: a file is read through what was opened: the swap during the ask reads the old target,
/// and the ask names where the opened file is.
#[tokio::test]
async fn read_of_a_link_swapped_while_asked_reads_the_file_that_was_judged() {
    let fx = Fx::new();
    std::fs::write(fx.root.join("real.txt"), "mine\n").unwrap();
    let link = fx.root.join("l.txt");
    std::os::unix::fs::symlink(fx.root.join("real.txt"), &link).unwrap();
    let (out, asks) = fx
        .run(
            &ReadTool,
            json!({"filePath": link}),
            keys::READ,
            &link,
            &fx.secret.join("keys.json"),
        )
        .await;
    let text = said(&out);
    assert!(text.contains("1: mine") && !text.contains(SECRET), "{text}");
    let read = asks.iter().find(|a| a.permission == keys::READ).unwrap();
    assert!(read.patterns.iter().any(|p| p == "real.txt"), "{read:?}");
}

/// T89-001 (its known limit): a folder is listed through its descriptor, not by name after the ask.
#[tokio::test]
async fn read_of_a_folder_swapped_while_asked_lists_the_folder_that_was_judged() {
    let fx = Fx::new();
    std::fs::create_dir_all(fx.root.join("real/sub")).unwrap();
    std::fs::write(fx.root.join("real/a.txt"), "a").unwrap();
    let link = fx.root.join("l");
    std::os::unix::fs::symlink(fx.root.join("real"), &link).unwrap();
    let (out, _) = fx
        .run(
            &ReadTool,
            json!({"filePath": link}),
            keys::READ,
            &link,
            &fx.secret,
        )
        .await;
    let text = said(&out);
    assert!(
        text.contains("<entries>\na.txt\nsub/\n</entries>"),
        "{text}"
    );
    assert!(!text.contains("keys.json"), "{text}");
}

/// T89-002: `grep`, `glob` and `list` walk below where their root was when it was opened: the
/// root's link swapped at their own ask changes nothing, and `grep` judges each file by the
/// kernel's path of what it opened.
#[tokio::test]
async fn grep_glob_and_list_walk_the_folder_that_was_judged() {
    let cases: [(&dyn Tool, &'static str, serde_json::Value); 3] = [
        (&GrepTool, keys::GREP, json!({"pattern": "T89"})),
        (&GlobTool, keys::GLOB, json!({"pattern": "*.json"})),
        (&ListTool, keys::LIST, json!({})),
    ];
    for (tool, key, mut args) in cases {
        let fx = Fx::new();
        std::fs::create_dir_all(fx.root.join("real")).unwrap();
        std::fs::write(fx.root.join("real/mine.json"), "T89 mine\n").unwrap();
        let link = fx.root.join("l");
        std::os::unix::fs::symlink(fx.root.join("real"), &link).unwrap();
        args["path"] = json!(link);
        let (out, asks) = fx.run(tool, args, key, &link, &fx.secret).await;
        let text = said(&out);
        assert!(text.contains("mine.json"), "{key}: {text}");
        assert!(
            !text.contains("keys.json") && !text.contains(SECRET),
            "{key}: {text}"
        );
        // The ask that judges the walk names the opened folder.
        let real = fx.root.join("real").display().to_string();
        let asked = asks.iter().find(|a| a.permission == key).unwrap();
        assert!(
            asked.metadata.to_string().contains(&real)
                || asked.patterns.iter().any(|p| p == "real"),
            "{key}: {asked:?}"
        );
        if key == keys::GREP {
            let read = asks.iter().find(|a| a.permission == keys::READ).unwrap();
            assert!(
                read.patterns.iter().any(|p| p == "real/mine.json"),
                "{read:?}"
            );
            // Shown as the model named it.
            assert!(
                text.contains(&format!("{}/mine.json", link.display())),
                "{text}"
            );
        }
    }
}
