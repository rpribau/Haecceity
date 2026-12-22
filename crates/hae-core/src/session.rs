//! Session state and JSON persistence.

use std::path::{Path, PathBuf};

use hae_protocol::{Message, Todo, Usage};
use serde::{Deserialize, Serialize};

use crate::CoreError;

/// Version of the session file format, stored as the top-level `format_version` key. A file
/// without the key is version 1 (written before the key existed; same shape). Bump this when a
/// change to [`Session`] or to `hae_protocol::Message` would make an older `hae` misread a file.
///
/// 2 (PV1): `provider`; `model` is the id on that provider. A file without `provider` (1)
/// loads as `nvidia`, which is what it ran on.
pub const SESSION_FORMAT_VERSION: u32 = 2;

/// A conversation. History excludes the system prompt (rebuilt every step).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub title: Option<String>,
    pub agent: String,
    /// The provider id (`hae_config::Config::provider_ids`); absent in version 1 files,
    /// which ran on `nvidia`.
    #[serde(default = "default_provider")]
    pub provider: String,
    /// The model id on `provider` (no provider segment; `Config::model_ref` makes the reference).
    pub model: String,
    pub thinking: bool,
    /// The thinking level's budget (`low` 1024, `medium` 4096; `None` = `high`), kept while
    /// thinking is off. Sent only to a model whose `verified_budgets` list it. Absent in older files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_budget: Option<u32>,
    /// The project root the session started in (`--continue` resumes within it). Absent in files
    /// written before the key existed; such sessions are resumed only with `--session`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<PathBuf>,
    pub messages: Vec<Message>,
    /// Index into `messages` of the latest compaction summary; the model sees only
    /// `messages[summary_index..]`.
    pub summary_index: Option<usize>,
    pub todos: Vec<Todo>,
    /// Usage of the last step (drives overflow detection).
    pub last_usage: Usage,
    /// Accumulated usage of the session.
    pub total_usage: Usage,
    /// Unix seconds.
    pub created_at: u64,
    pub updated_at: u64,
}

fn default_provider() -> String {
    hae_config::DEFAULT_PROVIDER.to_owned()
}

/// Listing entry for `--continue` / a session picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub id: String,
    pub title: Option<String>,
    pub updated_at: u64,
    pub project: Option<PathBuf>,
    /// Whether the session has a user message; `--continue` skips the rest.
    pub prompted: bool,
}

/// One JSON file per session under `dir` (`<data_dir>/sessions`), written atomically
/// (temp file + rename) after every step. shortcut: whole-file rewrite; switch to SQLite or
/// an append log when sessions get large.
#[derive(Debug, Clone)]
pub struct SessionStore {
    pub dir: PathBuf,
}

impl SessionStore {
    /// `<dir>/<id>.json`; ids that could escape `dir` are rejected.
    fn path(&self, id: &str) -> Result<PathBuf, CoreError> {
        // T45-005: an id is a file name and a field shown to the model: letters, digits, `_`, `-`,
        // `.` (not first), at most 128.
        if id.is_empty()
            || id.len() > 128
            || id.starts_with('.')
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
        {
            return Err(CoreError::SessionNotFound(id.to_owned()));
        }
        Ok(self.dir.join(format!("{id}.json")))
    }

    pub fn save(&self, session: &Session) -> Result<(), CoreError> {
        let path = self.path(&session.id)?;
        let io = |source| CoreError::Io {
            path: path.clone(),
            source,
        };
        std::fs::create_dir_all(&self.dir).map_err(io)?;
        let mut value = serde_json::to_value(session).map_err(|e| io(e.into()))?;
        value["format_version"] = SESSION_FORMAT_VERSION.into();
        let json = serde_json::to_vec(&value).map_err(|e| io(e.into()))?;
        let tmp = self.dir.join(format!(".{}.json.tmp", session.id));
        std::fs::write(&tmp, json).map_err(io)?;
        std::fs::rename(&tmp, &path).map_err(io)
    }

    pub fn load(&self, id: &str) -> Result<Session, CoreError> {
        let path = self.path(id)?;
        let text = std::fs::read_to_string(&path).map_err(|source| match source.kind() {
            std::io::ErrorKind::NotFound => CoreError::SessionNotFound(id.to_owned()),
            _ => CoreError::Io {
                path: path.clone(),
                source,
            },
        })?;
        let parse_error = |path, e: serde_json::Error| CoreError::Io {
            path,
            source: e.into(),
        };
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| parse_error(path.clone(), e))?;
        // Missing means 1; a non-integer is treated as unknown (newer), never guessed at.
        let found = match value.get("format_version") {
            None => 1,
            Some(v) => v.as_u64().unwrap_or(u64::MAX),
        };
        if found > u64::from(SESSION_FORMAT_VERSION) {
            return Err(CoreError::SessionFormat {
                path,
                found,
                known: SESSION_FORMAT_VERSION,
            });
        }
        let session: Session = serde_json::from_value(value).map_err(|e| parse_error(path, e))?;
        // T45-005: the file's `id` must be its name; another is a forged or moved file.
        if session.id != id {
            return Err(CoreError::SessionNotFound(id.to_owned()));
        }
        Ok(session)
    }

    /// Most recently updated first.
    pub fn list(&self) -> Result<Vec<SessionSummary>, CoreError> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(CoreError::Io {
                    path: self.dir.clone(),
                    source,
                });
            }
        };
        let mut sessions: Vec<SessionSummary> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let id = name.strip_suffix(".json")?;
                // Unreadable or foreign files are skipped rather than failing the listing.
                let s = self.load(id).ok()?;
                let prompted = s.messages.iter().any(|m| matches!(m, Message::User { .. }));
                Some(SessionSummary {
                    id: s.id,
                    title: s.title,
                    updated_at: s.updated_at,
                    project: s.project,
                    prompted,
                })
            })
            .collect();
        sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        Ok(sessions)
    }

    /// The `limit` most recently written sessions (file modification time), loaded, newest
    /// `updated_at` first; unreadable or foreign files are skipped (AG4 `session_search`).
    pub fn recent(&self, limit: usize) -> Result<Vec<Session>, CoreError> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(CoreError::Io {
                    path: self.dir.clone(),
                    source,
                });
            }
        };
        let mut files: Vec<(std::time::SystemTime, String)> = entries
            .flatten()
            .filter_map(|e| {
                let id = e
                    .file_name()
                    .into_string()
                    .ok()?
                    .strip_suffix(".json")?
                    .to_owned();
                Some((e.metadata().ok()?.modified().ok()?, id))
            })
            .collect();
        files.sort_by(|a, b| b.cmp(a));
        files.truncate(limit);
        // `load` refuses ids that could leave `dir`; the temp files (`.id.json.tmp`) never match.
        let mut sessions: Vec<Session> = files
            .iter()
            .filter_map(|(_, id)| self.load(id).ok())
            .collect();
        sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        Ok(sessions)
    }

    /// Whether a saved session other than `current` exists (no file is parsed).
    pub fn has_other(&self, current: &str) -> bool {
        std::fs::read_dir(&self.dir).is_ok_and(|entries| {
            entries.flatten().any(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.strip_suffix(".json")
                    .is_some_and(|id| id != current && !id.starts_with('.'))
            })
        })
    }

    /// The most recently updated session of `project` that has a prompt: what `--continue` resumes.
    pub fn latest(&self, project: &Path) -> Result<Option<SessionSummary>, CoreError> {
        Ok(self
            .list()?
            .into_iter()
            .find(|s| s.prompted && s.project.as_deref() == Some(project)))
    }

    /// T51-010: `latest`, plus one line (file and reason) for each session file that cannot be
    /// read and was written after the one chosen (all of them when none was), so `--continue`
    /// never falls back to an older session without saying so.
    pub fn latest_noting(
        &self,
        project: &Path,
    ) -> Result<(Option<SessionSummary>, Vec<String>), CoreError> {
        let found = self.latest(project)?;
        let after = found.as_ref().and_then(|s| {
            std::fs::metadata(self.path(&s.id).ok()?)
                .ok()?
                .modified()
                .ok()
        });
        let mut skipped = Vec::new();
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".json").filter(|id| !id.starts_with('.')) else {
                continue;
            };
            let newer = match (after, e.metadata().and_then(|m| m.modified())) {
                (Some(after), Ok(mtime)) => mtime > after,
                _ => true,
            };
            if let (true, Err(reason)) = (newer, self.load(id)) {
                skipped.push(format!("{} was skipped: {reason}", e.path().display()));
            }
        }
        Ok((found, skipped))
    }
}
