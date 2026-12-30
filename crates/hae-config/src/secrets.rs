//! ST7a (SETTINGS-UI.md §8.5, `[A15]`, `[A16]`): the secrets a person types in the page for a
//! server, `<data_dir>/secrets/<id>`: the folder 0700, one file per secret, 0600, named by 32
//! random hexadecimal digits. The settings hold only a `{file:…}` reference the host composed, so
//! a settings file or a server list can be copied without the secret.
//!
//! A file is never changed: a new value is a new file, the reference moves to it, then the old
//! file is deleted. No function here prints, logs or returns a secret; an error is a fixed
//! sentence.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::keys::{self, KeyFileError, Secret};

/// The folder under the data folder that holds the secret files and nothing else.
pub const DIR: &str = "secrets";
const ID_LEN: usize = 32;

/// Why a secret was not kept; each is one fixed sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    #[error("the folder Haecceity keeps secrets in is a link or not a folder")]
    FolderIsLink,
    #[error("other accounts on this computer can write in the folder Haecceity keeps secrets in")]
    FolderWritable,
    #[error("the folder Haecceity keeps secrets in belongs to another account")]
    NotOwned,
    #[error(
        "the folder Haecceity keeps secrets in is inside a project; a secret is never kept in one"
    )]
    InProject,
    #[error("the secret cannot be written on this computer")]
    Io,
}

/// A new name for a secret file.
pub fn new_id() -> String {
    format!("{:016x}{:016x}", keys::random(), keys::random())
}

fn is_id(name: &str) -> bool {
    name.len() == ID_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The reference to the secret `id`, as the settings hold it: from the home folder when the data
/// folder is in it. `None` when the path cannot be written in one (a `}` or bytes that are not
/// text).
pub fn reference(data_dir: &Path, id: &str) -> Option<String> {
    let file = std::path::absolute(data_dir).ok()?.join(DIR).join(id);
    let home = std::env::home_dir().and_then(|h| file.strip_prefix(h).ok().map(Path::to_path_buf));
    let path = match &home {
        Some(rest) => format!("~/{}", rest.to_str()?),
        None => file.to_str()?.to_owned(),
    };
    (!path.contains(['{', '}'])).then(|| format!("{{file:{path}}}"))
}

/// Whether `path` has the shape of a secret file: `…/secrets/<32 hexadecimal digits>`. By shape,
/// so a settings file copied from another computer still names a secret there is none of here
/// (`[A15]`).
pub fn is_secret_path(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(is_id)
        && path.parent().and_then(Path::file_name) == Some(DIR.as_ref())
}

/// The paths of the secret files `text` refers to.
fn referred(text: &str) -> impl Iterator<Item = &str> {
    text.split("{file:")
        .skip(1)
        .filter_map(|t| t.split_once('}').map(|(path, _)| path))
        .filter(|p| is_secret_path(Path::new(p)))
}

/// Whether `text` holds a reference to a secret file.
pub fn holds_reference(text: &str) -> bool {
    referred(text).next().is_some()
}

/// The ids of `data_dir`'s own secrets that any string of `value` refers to.
pub fn ids(data_dir: &Path, value: &Value) -> BTreeSet<String> {
    fn walk(dir: &Path, value: &Value, out: &mut BTreeSet<String>) {
        match value {
            Value::String(s) => out.extend(referred(s).filter_map(|p| {
                let path = PathBuf::from(crate::paths::expand_home(p));
                let id = path.file_name()?.to_str()?.to_owned();
                (keys::real_path(path.parent()?) == dir).then_some(id)
            })),
            Value::Array(items) => items.iter().for_each(|v| walk(dir, v, out)),
            Value::Object(map) => map.values().for_each(|v| walk(dir, v, out)),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    walk(&keys::real_path(&data_dir.join(DIR)), value, &mut out);
    out
}

/// Whether `path` is in the secret folder of `data_dir` (as written, or through a link), or has
/// the shape of a secret file: a project's settings never read one.
pub(crate) fn is_ours(data_dir: Option<&Path>, path: &Path) -> bool {
    let real = keys::real_path(path);
    is_secret_path(path)
        || is_secret_path(&real)
        || data_dir.is_some_and(|d| {
            let dir = d.join(DIR);
            path.starts_with(&dir) || real.starts_with(keys::real_path(&dir))
        })
}

/// Writes `secret` as the new secret `id`: the folder created 0700, the file 0600 and only ever a
/// new one (never through a link). Refuses a folder that is a link, another account's, writable
/// by others, or inside one of `project` or any git work tree.
pub fn save(
    data_dir: &Path,
    project: &[&Path],
    id: &str,
    secret: &Secret,
) -> Result<(), SecretError> {
    if !is_id(id) {
        return Err(SecretError::Io);
    }
    let dir = data_dir.join(DIR);
    private_folder(&dir, project)?;
    hae_protocol::text::hold(secret.expose());
    let path = dir.join(id);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|_| SecretError::Io)?;
    let written = file
        .write_all(secret.expose().as_bytes())
        .and_then(|()| file.sync_all());
    if written.is_err() {
        let _ = fs::remove_file(&path);
        return Err(SecretError::Io);
    }
    if let Ok(d) = File::open(&dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// `dir` may hold a secret: not in a project or a git work tree, a real folder of this user that no
/// one else writes; made 0700 when missing. The sign-in folders' rule too (T92-005).
pub fn private_folder(dir: &Path, project: &[&Path]) -> Result<(), SecretError> {
    if keys::refused_place(dir, project) {
        return Err(SecretError::InProject);
    }
    keys::folder(dir).map_err(|e| match e {
        KeyFileError::FolderIsLink => SecretError::FolderIsLink,
        KeyFileError::FolderWritable => SecretError::FolderWritable,
        KeyFileError::NotOwned => SecretError::NotOwned,
        _ => SecretError::Io,
    })
}

/// The secret at `path`, or why it is not used (a fixed reason): only a private regular file of
/// this account, and not for a `hae` that a session started (T56-010's rule for the model keys).
pub(crate) fn read(path: &Path) -> Result<String, &'static str> {
    if keys::under_session() {
        return Err("a session started this Haecceity");
    }
    let value = String::from_utf8(keys::read_private(path)?).map_err(|_| "it is not text")?;
    hae_protocol::text::hold(&value);
    Ok(value)
}

/// Deletes the secrets `before` (what the person's files held) refers to and those files, in
/// `config_dir`, no longer do. Called after the write, so a reference never names a file that is
/// gone. `false` when one stays: the files cannot be read now, or the file cannot be deleted.
pub fn forget(data_dir: &Path, config_dir: &Path, before: &Value) -> bool {
    let old = ids(data_dir, before);
    if old.is_empty() {
        return true;
    }
    let (Ok(settings), Ok(servers)) = (
        crate::write::snapshot(config_dir),
        crate::mcp_write::read_user_servers(config_dir),
    ) else {
        return false;
    };
    let mut kept = ids(data_dir, &settings.value);
    kept.extend(ids(data_dir, &Value::Object(servers)));
    old.difference(&kept)
        .filter(|id| !delete(data_dir, id))
        .count()
        == 0
}

/// Deletes one secret file; a missing one is no error.
pub fn delete(data_dir: &Path, id: &str) -> bool {
    is_id(id)
        && match fs::remove_file(data_dir.join(DIR).join(id)) {
            Ok(()) => true,
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;

    const PLANTED: &str = "planted-secret-st7a";

    fn secret() -> Secret {
        Secret::new(PLANTED.into())
    }

    #[test]
    fn a_secret_is_a_new_private_file_and_a_reference_names_it() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path().join("data/hae");
        let id = new_id();
        assert!(is_id(&id) && id != new_id());
        save(&data, &[], &id, &secret()).unwrap();
        let file = data.join(DIR).join(&id);
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&file), mode(&data.join(DIR))), (0o600, 0o700));
        assert_eq!(read(&file).unwrap(), PLANTED);
        // Never over a file that is there, nor through a link.
        assert_eq!(save(&data, &[], &id, &secret()), Err(SecretError::Io));
        let other = new_id();
        std::os::unix::fs::symlink(home.path().join("x"), data.join(DIR).join(&other)).unwrap();
        assert_eq!(save(&data, &[], &other, &secret()), Err(SecretError::Io));
        assert!(!home.path().join("x").exists());

        let text = format!("Bearer {}", reference(&data, &id).unwrap());
        assert!(holds_reference(&text));
        let value = json!({"mcp": {"docs": {"headers": {"Authorization": text}}}});
        assert_eq!(ids(&data, &value), BTreeSet::from([id.clone()]));
        // Another folder's secret is not ours to delete.
        assert!(ids(&home.path().join("else"), &value).is_empty());
        // Kept while a file of the person refers to it, or cannot be read.
        let config = home.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("hae.jsonc"), value.to_string()).unwrap();
        assert!(forget(&data, &config, &value));
        assert!(file.exists());
        fs::write(config.join("hae.jsonc"), "{}").unwrap();
        fs::write(config.join("mcp.json"), "{ broken").unwrap();
        assert!(!forget(&data, &config, &value));
        assert!(file.exists());
        fs::remove_file(config.join("mcp.json")).unwrap();
        assert!(forget(&data, &config, &value));
        assert!(!file.exists());
    }

    #[test]
    fn a_place_that_is_not_private_is_refused() {
        let home = tempfile::tempdir().unwrap();
        let at = |name: &str| home.path().join(name);
        let try_save = |data: &Path, project: &[&Path]| save(data, project, &new_id(), &secret());
        fs::create_dir_all(at("link")).unwrap();
        fs::create_dir_all(at("elsewhere")).unwrap();
        std::os::unix::fs::symlink(at("elsewhere"), at("link/secrets")).unwrap();
        assert_eq!(try_save(&at("link"), &[]), Err(SecretError::FolderIsLink));
        fs::create_dir_all(at("open/secrets")).unwrap();
        fs::set_permissions(at("open/secrets"), fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(try_save(&at("open"), &[]), Err(SecretError::FolderWritable));
        assert_eq!(
            try_save(&at("p/data"), &[&at("p")]),
            Err(SecretError::InProject)
        );
        fs::create_dir_all(at("repo/.git")).unwrap();
        assert_eq!(try_save(&at("repo/data"), &[]), Err(SecretError::InProject));
        assert_eq!(fs::read_dir(at("elsewhere")).unwrap().count(), 0);
    }

    #[test]
    fn only_a_private_regular_file_is_read() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("f");
        fs::write(&file, PLANTED).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        let why = read(&file).unwrap_err();
        assert!(!why.contains(PLANTED));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(read(&file).is_ok());
        std::os::unix::fs::symlink(&file, home.path().join("l")).unwrap();
        assert!(read(&home.path().join("l")).is_err());
    }
}
