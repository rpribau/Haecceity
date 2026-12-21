//! PDF text ([A16], S26): `pdf-extract` runs in a **child process** (`hae __pdf-extract`: bytes on stdin, text
//! on stdout, no environment, 10 s wall clock, CPU and address-space limits where the platform allows, killed on
//! timeout), one at a time. A panic, abort or stack overflow in the parser kills only the child. First 100 pages; no
//! OCR; no text layer is an error of its own.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Semaphore;

/// Largest PDF accepted (§3.1).
pub const MAX_BYTES: usize = 20 << 20;
pub const MAX_PAGES: usize = 100;
const WALL: Duration = Duration::from_secs(10);
/// Text read back from the child (more is cut).
const MAX_OUT: usize = 8 << 20;
/// Written by the child just before its answer, so anything printed before it is ignored.
const MARK: &str = "\n%%hae-pdf-pages%%\n";
/// One extraction at a time, process-wide.
static SLOT: Semaphore = Semaphore::const_new(1);

/// How to start the child. The default is this executable with the hidden subcommand.
#[derive(Debug, Clone)]
pub struct PdfRunner {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Environment of the child (empty in production; tests pass a marker to the test binary).
    pub env: Vec<(String, String)>,
}

impl Default for PdfRunner {
    fn default() -> Self {
        PdfRunner {
            program: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("hae")),
            args: vec!["__pdf-extract".into()],
            env: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PdfError {
    #[error("PDF larger than 20 MiB")]
    TooLarge,
    #[error("no text layer (scanned PDF)")]
    NoTextLayer,
    #[error("PDF text extraction took longer than 10 s")]
    Timeout,
    #[error("unreadable PDF ({0})")]
    Failed(String),
}

impl PdfRunner {
    /// The text of each page (first 100).
    pub async fn pages(&self, bytes: &[u8]) -> Result<Vec<String>, PdfError> {
        if bytes.len() > MAX_BYTES {
            return Err(PdfError::TooLarge);
        }
        let _slot = SLOT
            .acquire()
            .await
            .map_err(|e| PdfError::Failed(e.to_string()))?;
        let mut child = tokio::process::Command::new(&self.program)
            .args(&self.args)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| PdfError::Failed(format!("cannot start the extractor: {e}")))?;
        let mut stdin = child.stdin.take().expect("piped");
        let mut stdout = child.stdout.take().expect("piped");
        let input = bytes.to_vec();
        let run = async move {
            let write = async move {
                let _ = stdin.write_all(&input).await;
                drop(stdin);
            };
            let mut out = Vec::new();
            let mut limited = (&mut stdout).take(MAX_OUT as u64);
            let read = limited.read_to_end(&mut out);
            let (_, read) = futures::future::join(write, read).await;
            read.map(|_| out)
        };
        let out = match tokio::time::timeout(WALL, run).await {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => return Err(PdfError::Failed(e.to_string())),
            Err(_) => {
                let _ = child.kill().await;
                return Err(PdfError::Timeout);
            }
        };
        let status = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        let ok = matches!(status, Ok(Ok(s)) if s.success());
        let text = String::from_utf8_lossy(&out);
        let answer = text.rfind(MARK).map(|i| &text[i + MARK.len()..]);
        let pages: Vec<String> = match (
            ok,
            answer.and_then(|a| serde_json::from_str::<Result<Vec<String>, String>>(a.trim()).ok()),
        ) {
            (true, Some(Ok(pages))) => pages,
            (_, Some(Err(why))) => return Err(PdfError::Failed(why)),
            _ => {
                let _ = child.kill().await;
                return Err(PdfError::Failed("the extractor crashed".into()));
            }
        };
        if pages.iter().all(|p| p.trim().is_empty()) {
            return Err(PdfError::NoTextLayer);
        }
        Ok(pages.into_iter().take(MAX_PAGES).collect())
    }
}

/// The child's side: read a PDF from stdin, print `MARK` and a JSON `Ok(pages)` or `Err(reason)`, return the exit
/// code. `hae __pdf-extract` calls this and exits; nothing else runs in that process.
pub fn child_main() -> i32 {
    limit_self();
    use std::io::{Read, Write};
    let mut buf = Vec::new();
    if std::io::stdin()
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .is_err()
        || buf.len() > MAX_BYTES
    {
        return 2;
    }
    let result: Result<Vec<String>, String> =
        match pdf_extract::extract_text_from_mem_by_pages(&buf) {
            Ok(mut pages) => {
                pages.truncate(MAX_PAGES);
                Ok(pages)
            }
            Err(e) => Err(e.to_string().chars().take(200).collect()),
        };
    let mut out = std::io::stdout().lock();
    let json = serde_json::to_string(&result).unwrap_or_else(|_| "{\"Err\":\"encoding\"}".into());
    let written = out
        .write_all(MARK.as_bytes())
        .and_then(|()| out.write_all(json.as_bytes()))
        .and_then(|()| out.flush());
    i32::from(written.is_err())
}

/// CPU 10 s and 512 MiB of address space for this process, where the platform allows (Linux enforces both; macOS
/// enforces CPU only). Failures are ignored: the wall clock in the parent still applies.
fn limit_self() {
    #[cfg(unix)]
    {
        use nix::sys::resource::{Resource, setrlimit};
        let _ = setrlimit(Resource::RLIMIT_CPU, 10, 10);
        #[cfg(target_os = "linux")]
        let _ = setrlimit(Resource::RLIMIT_AS, 512 << 20, 512 << 20);
    }
}
