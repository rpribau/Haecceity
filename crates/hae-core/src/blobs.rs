//! The pictures of a chat, outside its session file (docs/design/ATTACH-STEER-IMAGES.md D4,
//! §10.2, `[A5]`): `<data_dir>/blobs/<session id>/<sha256>`, written once, folders `0700`, files
//! `0600`. The session file, the events and the wire hold a [`Picture`] with the hash; the bytes
//! are read only to build a provider request ([`Blobs::fill`]) and to draw the picture
//! (`blob/get`, through [`Blobs::open`]). The folder is a row of the credential table: no tool
//! and no child reaches it. It is not read through `hae_config::opened`, whose judge refuses
//! that row to every reader: what is here the engine judged before it wrote it.
//!
//! Nothing sweeps the folder (`[A3]`): a blob goes with its chat ([`Blobs::remove_session`]), or
//! with the last message that named it, once the person went back over that for good
//! ([`Blobs::remove`], REWIND.md D17).

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hae_protocol::{Message, Picture};
use hae_tools::builtin::sniff_image;
use sha2::{Digest, Sha256};

use crate::SessionStore;
use crate::session::{private, valid_id};

/// The largest picture kept or served (the `read` tool's limit).
pub const MAX_BYTES: usize = 3_750_000;
/// Pictures sent with one request, and their base64 bytes together: the newest stay (the
/// Anthropic dialect's own limits).
const MAX_SENT: usize = 20;
const MAX_SENT_BASE64: usize = 20_000_000;

/// `<data_dir>/blobs`. Every method takes the id of the session the caller holds, never one a
/// client named.
#[derive(Debug, Clone)]
pub struct Blobs {
    root: PathBuf,
}

impl Blobs {
    /// The blob folder beside `store`'s sessions folder.
    pub fn beside(store: &SessionStore) -> Self {
        Self {
            root: store.dir.with_file_name("blobs"),
        }
    }

    /// `<data_dir>`, whose places no reader reads for a model.
    pub(crate) fn data_dir(&self) -> Option<&Path> {
        self.root.parent()
    }

    /// Keeps `bytes`, a picture by its content, for `session`; the same picture twice is one file.
    /// The reference to store, without the bytes.
    pub fn put(&self, session: &str, bytes: &[u8]) -> io::Result<Picture> {
        let Some((media_type, size)) = sniff_image(bytes) else {
            return Err(io::Error::other("not a PNG, JPEG, GIF or WebP picture"));
        };
        if bytes.len() > MAX_BYTES {
            return Err(too_large());
        }
        let dir = self.dir(session)?;
        for folder in [&self.root, &dir] {
            std::fs::create_dir_all(folder)?;
            real_folder(folder)?;
            private(folder, 0o700);
        }
        let (width, height) = size.unwrap_or_default();
        let picture = Picture {
            media_type: media_type.to_owned(),
            width,
            height,
            bytes: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(bytes)),
            data: None,
            unsent: false,
        };
        let path = dir.join(&picture.sha256);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if !m.is_file() => return Err(io::Error::other(IN_THE_WAY)),
            Ok(m) if m.len() == picture.bytes => return Ok(picture),
            _ => {}
        }
        let tmp = dir.join(format!(".{:016x}.tmp", crate::retry::random_u64()));
        let written = write_new(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, &path));
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written.map(|()| picture)
    }

    /// The picture `sha256` of `session`: its kind, sniffed again from the bytes, and the bytes.
    pub fn open(&self, session: &str, sha256: &str) -> io::Result<(&'static str, Vec<u8>)> {
        if !is_hash(sha256) {
            return Err(io::Error::other("not the name of a picture"));
        }
        let dir = self.dir(session)?;
        real_folder(&self.root)?;
        real_folder(&dir)?;
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(
            &mut options,
            nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK,
        );
        let file = options.open(dir.join(sha256))?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other(IN_THE_WAY));
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > MAX_BYTES {
            return Err(too_large());
        }
        match sniff_image(&bytes) {
            Some((media_type, _)) => Ok((media_type, bytes)),
            None => Err(io::Error::other("the file is not a picture")),
        }
    }

    /// Removes every picture of `session`. `Ok(false)`: it had none.
    pub fn remove_session(&self, session: &str) -> io::Result<bool> {
        let dir = self.dir(session)?;
        match real_folder(&self.root).and_then(|()| std::fs::remove_dir_all(&dir)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Removes the picture `sha256` of `session`, once no message of the chat names it.
    pub fn remove(&self, session: &str, sha256: &str) -> io::Result<()> {
        if !is_hash(sha256) {
            return Err(io::Error::other("not the name of a picture"));
        }
        let dir = self.dir(session)?;
        real_folder(&self.root)?;
        real_folder(&dir)?;
        match std::fs::remove_file(dir.join(sha256)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// `messages` is the copy of the history one request gets: the base64 of the newest pictures
    /// is put into it, those of tool results and of the person's messages alike, within
    /// [`MAX_SENT`] and [`MAX_SENT_BASE64`]. The line of a person's picture that is not sent says
    /// so, and that of an MCP tool's (AT8), which then leaves the copy; a `read`'s keeps its
    /// reference with no `data`, which the dialect says (for a model that reads none its text says
    /// it, and the reference goes too). A pruned picture (`unsent`) leaves the
    /// copy as if its result had none.
    pub fn fill(&self, session: &str, messages: &mut [Message], reads_images: bool) {
        let mut left = MAX_SENT;
        let mut room = MAX_SENT_BASE64;
        let mut send = |p: &mut Picture| {
            if left == 0 || p.unsent {
                p.data = None;
                return;
            }
            if p.data.is_none() {
                match self.open(session, &p.sha256) {
                    Ok((media_type, bytes)) => {
                        p.media_type = media_type.to_owned();
                        p.data = Some(STANDARD.encode(bytes));
                    }
                    Err(e) => {
                        tracing::warn!(picture = %p.sha256, error = %e, "a picture is not sent");
                        return;
                    }
                }
            }
            let len = p.data.as_ref().map_or(0, String::len);
            if len > room {
                // The newest stay: nothing older is sent after the first that does not fit.
                left = 0;
                p.data = None;
            } else {
                left -= 1;
                room -= len;
            }
        };
        for message in messages.iter_mut().rev() {
            match message {
                Message::Tool {
                    metadata, content, ..
                } => {
                    let Some(fields) = metadata.as_object_mut() else {
                        continue;
                    };
                    let Some(image) = fields.remove("image") else {
                        continue;
                    };
                    let Ok(mut picture) = serde_json::from_value::<Picture>(image) else {
                        continue;
                    };
                    if picture.unsent {
                        continue;
                    }
                    let line = hae_mcp::picture_line(&picture);
                    if reads_images {
                        send(&mut picture);
                    } else {
                        picture.data = None;
                    }
                    // The dialect's words ("read the file again") are a `read`'s.
                    if picture.data.is_none()
                        && let Some(rest) = content.strip_prefix(&line)
                        && (rest.is_empty() || rest.starts_with('\n'))
                    {
                        let why = if reads_images {
                            "no longer sent"
                        } else {
                            NOT_READ
                        };
                        *content = format!("[picture: {}, {why}]{rest}", pixels(&picture));
                        continue;
                    }
                    if !reads_images {
                        content.push_str(&format!("\n({NOT_READ})"));
                        continue;
                    }
                    fields.insert("image".into(), serde_json::json!(picture));
                }
                Message::User {
                    content,
                    attachments,
                    ..
                } => {
                    let count = attachments.iter().filter(|a| a.picture.is_some()).count();
                    let pictures = attachments.iter_mut().rev();
                    for (i, a) in pictures.filter(|a| a.picture.is_some()).enumerate() {
                        let Some(picture) = a.picture.as_mut() else {
                            continue;
                        };
                        let line = picture_line(count - i, &a.name, picture);
                        let instead = if reads_images {
                            send(picture);
                            "no longer sent".to_owned()
                        } else {
                            picture.data = None;
                            format!("{}, {NOT_READ}", pixels(picture))
                        };
                        if picture.data.is_none() {
                            let said = bracketed(count - i, &a.name, &instead);
                            *content = replace_line(content, &line, &said);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn dir(&self, session: &str) -> io::Result<PathBuf> {
        if !valid_id(session) {
            return Err(io::Error::other("not the id of a chat"));
        }
        Ok(self.root.join(session))
    }
}

pub(crate) const NOT_READ: &str = "not sent: this model does not read pictures";
const IN_THE_WAY: &str = "something that is not the chat's own file is in its place";

/// The line of a person's message that stands for its `n`th picture (from 1), as it is stored:
/// neutral, since the model may change (`[A21]`); [`Blobs::fill`] finds it by these words.
pub fn picture_line(n: usize, name: &str, picture: &Picture) -> String {
    bracketed(
        n,
        name,
        &format!("{}, {}", pixels(picture), picture.media_type),
    )
}

fn bracketed(n: usize, name: &str, rest: &str) -> String {
    format!("[picture {n}: {}, {rest}]", serde_json::json!(name))
}

fn pixels(picture: &Picture) -> String {
    format!("{}x{}", picture.width, picture.height)
}

/// `text` with each whole line that is `line` replaced.
fn replace_line(text: &str, line: &str, by: &str) -> String {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| if l == line { by } else { l })
        .collect();
    lines.join("\n")
}

/// 64 lowercase hex characters.
pub(crate) fn is_hash(name: &str) -> bool {
    name.len() == 64
        && name
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn too_large() -> io::Error {
    io::Error::other(format!(
        "The picture is larger than the limit of {MAX_BYTES} bytes."
    ))
}

/// `path` is a folder itself, not a link to one.
pub(crate) fn real_folder(path: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(path)?.is_dir() {
        Ok(())
    } else {
        Err(io::Error::other(IN_THE_WAY))
    }
}

pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}
