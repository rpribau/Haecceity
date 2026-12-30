//! Shared test fixture: a tempdir project and a recording `PermissionGate`.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use hae_tools::{
    OutputLimits, PermissionAsk, PermissionGate, Tool, ToolContext, ToolError, ToolOutput,
};
use tokio_util::sync::CancellationToken;

/// Records every ask; rejects the permissions listed in `reject`.
#[derive(Default)]
pub struct RecordingGate {
    pub asks: Mutex<Vec<PermissionAsk>>,
    pub reject: Mutex<Vec<String>>,
    /// The gate says the model reads images.
    pub images: std::sync::atomic::AtomicBool,
    /// Each `before_write` and `after_write`, as one line, with how many asks came before it and
    /// what the file held on the disk at that moment.
    pub writes: Mutex<Vec<String>>,
}

impl RecordingGate {
    pub fn asks(&self) -> Vec<PermissionAsk> {
        self.asks.lock().unwrap().clone()
    }

    pub fn permissions(&self) -> Vec<String> {
        self.asks().into_iter().map(|a| a.permission).collect()
    }
}

impl PermissionGate for RecordingGate {
    fn reads_images(&self) -> bool {
        self.images.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn before_write<'a>(&'a self, file: hae_tools::Replaced<'a>) -> BoxFuture<'a, ()> {
        let bytes = String::from_utf8_lossy(file.bytes.unwrap()).into_owned();
        let on_disk = std::fs::read_to_string(file.real).unwrap_or_default();
        self.writes.lock().unwrap().push(format!(
            "before {} existed={} mode={:o} linked={} asks={} {bytes:?} disk={on_disk:?}",
            file.real.file_name().unwrap().display(),
            file.existed,
            file.mode.unwrap_or(0),
            file.linked,
            self.asks.lock().unwrap().len(),
        ));
        Box::pin(async {})
    }

    fn after_write<'a>(&'a self, real: &'a Path, bytes: &'a [u8]) -> BoxFuture<'a, ()> {
        let on_disk = std::fs::read_to_string(real).unwrap();
        self.writes.lock().unwrap().push(format!(
            "after {} {:?} disk={on_disk:?}",
            real.file_name().unwrap().display(),
            String::from_utf8_lossy(bytes),
        ));
        Box::pin(async {})
    }

    fn ask(&self, request: PermissionAsk) -> BoxFuture<'_, Result<(), ToolError>> {
        let rejected = self.reject.lock().unwrap().contains(&request.permission);
        self.asks.lock().unwrap().push(request);
        Box::pin(async move {
            if rejected {
                Err(ToolError::Rejected { feedback: None })
            } else {
                Ok(())
            }
        })
    }
}

pub struct Fixture {
    pub tmp: tempfile::TempDir,
    pub root: PathBuf,
    pub gate: Arc<RecordingGate>,
    pub ctx: ToolContext,
}

impl Fixture {
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        let gate = Arc::new(RecordingGate::default());
        let ctx = ToolContext {
            session_id: "ses_test".into(),
            call_id: "call_1".into(),
            project_root: root.clone(),
            cwd: root.clone(),
            no_project: false,
            cancel: CancellationToken::new(),
            permissions: gate.clone(),
            todos: Arc::default(),
            limits: OutputLimits::default(),
            spill_dir: tmp.path().join("spill"),
        };
        Self {
            tmp,
            root,
            gate,
            ctx,
        }
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    pub fn write(&self, rel: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }

    pub async fn run(
        &self,
        tool: &dyn Tool,
        args: serde_json::Value,
    ) -> Result<ToolOutput, ToolError> {
        tool.execute(args, self.ctx.clone()).await
    }
}

pub fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}
