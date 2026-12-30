//! What a [`Policy`] says about one operation on one real path (links resolved, as the kernel
//! names the opened file). The same rows in the same order as the Seatbelt profile
//! (`crates/hae/src/launch.rs`, `macos::profile`): the last row that covers a path decides.
//! `crates/hae/tests/isolation.rs` compares the two on macOS.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use hae_config::child::{EnvFiles, EnvRule, Place, Policy, SERVE_PORTS};

/// What is at a path now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// A link, a pipe, a socket, a device.
    Other,
}

pub struct Judge(Policy);

impl Judge {
    /// The rows in the one spelling the kernel gives a path, which [`under`] counts on.
    pub fn new(mut policy: Policy) -> Self {
        let plain = |path: &mut PathBuf| *path = path.components().collect();
        for place in policy.no_read.iter_mut().chain(&mut policy.writable) {
            match place {
                Place::Folder(path) | Place::File(path) | Place::Named { under: path, .. } => {
                    plain(path)
                }
            }
        }
        policy.closed.iter_mut().for_each(plain);
        policy.open.iter_mut().for_each(plain);
        policy.no_write.iter_mut().for_each(plain);
        policy.brokers.iter_mut().for_each(plain);
        Self(policy)
    }

    /// Whether the content of `path` (a folder's: its names) may be read.
    pub fn read(&self, path: &Path, kind: Kind) -> bool {
        (kind != Kind::File || self.env_open(path, kind)) && !self.closed(path)
    }

    /// Whether the content of `path` may be changed.
    pub fn write(&self, path: &Path, kind: Kind) -> bool {
        (kind != Kind::File || self.env_open(path, kind)) && self.change(path)
    }

    /// Whether the mode, owner, times or attributes of `path` may be changed.
    pub fn change(&self, path: &Path) -> bool {
        let writable = || self.0.writable.iter().any(|place| covers(place, path));
        (!self.0.no_write.iter().any(|row| under(path, row)) || writable()) && !self.closed(path)
    }

    /// Whether `path` may lose its name: removed, renamed, or replaced by another.
    pub fn remove(&self, path: &Path, kind: Kind) -> bool {
        self.env_open(path, kind) && self.change(path) && !self.anchor(path)
    }

    /// Whether `path` may get a second name, which would be another way to the same content.
    pub fn link(&self, path: &Path, kind: Kind) -> bool {
        self.read(path, kind) && self.write(path, kind)
    }

    /// Whether something may be made at `path`, where nothing is.
    pub fn create(&self, path: &Path) -> bool {
        self.change(path) && !self.anchor(path)
    }

    /// Whether the socket at `path` may be connected to.
    pub fn connect(&self, path: &Path) -> bool {
        !self.0.brokers.iter().any(|row| under(path, row))
    }

    /// Rule N (T67-002): whether `port` may be connected to, on any host, and
    /// listened on.
    pub fn port_open(&self, port: u16) -> bool {
        !SERVE_PORTS.contains(&port)
    }

    fn closed(&self, path: &Path) -> bool {
        let own = |rows: &[PathBuf]| rows.iter().any(|row| under(path, row));
        self.0.no_read.iter().any(|place| covers(place, path))
            || own(&self.0.closed) && !own(&self.0.open)
            || !self.connect(path)
    }

    fn anchor(&self, path: &Path) -> bool {
        self.0.anchors.iter().any(|a| a == path)
    }

    /// T95-001's rules: a regular file by any of them; a folder only by a pattern that also covers
    /// what a folder of that name holds (`x.env.d`), so a folder called `.env` is as any other.
    fn env_open(&self, path: &Path, kind: Kind) -> bool {
        let covering = |rule: &&EnvRule| match (&rule.files, kind) {
            (_, Kind::Other) => false,
            (EnvFiles::File(file), _) => kind == Kind::File && file == path,
            (EnvFiles::Named(pattern), _) => {
                (kind == Kind::File || pattern.ends_with('*'))
                    && matches(path.as_os_str().as_encoded_bytes(), pattern.as_bytes())
            }
        };
        let last = self.0.env.iter().rev().find(covering);
        last.is_none_or(|rule| rule.open)
    }
}

fn covers(place: &Place, path: &Path) -> bool {
    match place {
        Place::Folder(dir) => under(path, dir),
        Place::File(file) => path == file,
        // The entry and everything below it.
        Place::Named { under: dir, name } if under(path, dir) => {
            path.strip_prefix(dir).is_ok_and(|rest| {
                let mut parts = rest.iter();
                parts.next().is_some() && parts.next().is_some_and(|n| n == name.as_str())
            })
        }
        Place::Named { .. } => false,
    }
}

/// `Path::starts_with` for two plain paths, on their bytes: asked some twenty times for each file
/// a program opens, it was most of a judgement.
fn under(path: &Path, dir: &Path) -> bool {
    let (path, dir) = (
        path.as_os_str().as_encoded_bytes(),
        dir.as_os_str().as_encoded_bytes(),
    );
    (path.strip_prefix(dir)).is_some_and(|rest| matches!(rest, [] | [b'/', ..]) || dir == b"/")
}

/// `*` (any run, `/` included) and `?` (one character), letters in any case: a permission rule's
/// pattern on the bytes of a path, which need not be UTF-8.
fn matches(path: &[u8], pattern: &[u8]) -> bool {
    // Most files end otherwise than the pattern does: said without going through the path.
    let wild = |b: &u8| matches!(b, b'*' | b'?');
    let end = &pattern[pattern.iter().rposition(wild).map_or(0, |at| at + 1)..];
    if path.len() < end.len() || !path[path.len() - end.len()..].eq_ignore_ascii_case(end) {
        return false;
    }
    let (mut i, mut p) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while i < path.len() {
        match pattern.get(p) {
            Some(b'*') => {
                star = Some((p, i));
                p += 1;
            }
            Some(b'?') => {
                i += 1;
                while path.get(i).is_some_and(|b| b & 0xC0 == 0x80) {
                    i += 1;
                }
                p += 1;
            }
            Some(c) if c.eq_ignore_ascii_case(&path[i]) => {
                i += 1;
                p += 1;
            }
            _ => match star {
                Some((at, from)) => {
                    star = Some((at, from + 1));
                    (p, i) = (at + 1, from + 1);
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|c| *c == b'*')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(pattern: &str, open: bool) -> EnvRule {
        EnvRule {
            files: EnvFiles::Named(pattern.into()),
            open,
        }
    }

    fn judge(extra: Vec<EnvRule>) -> Judge {
        let mut env = hae_config::child::built_in_env_rules();
        env.extend(extra);
        Judge::new(Policy {
            closed: vec!["/h/data".into()],
            open: vec!["/h/data/skills-hub".into()],
            env,
            no_read: vec![
                Place::Folder("/d/model-keys".into()),
                Place::File("/d/catalog.key".into()),
                Place::Named {
                    under: "/d/team".into(),
                    name: "publish.key".into(),
                },
            ],
            no_write: vec!["/c".into(), "/d".into()],
            writable: vec![Place::Named {
                under: "/d/team".into(),
                name: "repo".into(),
            }],
            brokers: vec!["/tmp/tmux-1".into()],
            anchors: vec!["/".into(), "/home".into()],
        })
    }

    /// T146-004: a closed folder is not read or listed, but for the open folders below it.
    #[test]
    fn a_closed_folder_opens_only_what_is_named() {
        let j = judge(Vec::new());
        let read = |path: &str, kind| j.read(Path::new(path), kind);
        assert!(!read("/h/data", Kind::Folder));
        assert!(!read("/h/data/memory/notes.md", Kind::File));
        assert!(!read("/h/data/a-later-feature", Kind::Folder));
        assert!(read("/h/data/skills-hub/s/run.sh", Kind::File));
        assert!(read("/h/database", Kind::Folder));
    }

    /// The names that are closed are the ones `guarded_read` asks for, in any case.
    #[test]
    fn a_file_is_closed_when_the_one_definition_guards_it() {
        let j = judge(Vec::new());
        for name in [
            ".env",
            "prod.env",
            "UP.ENV",
            ".Env.Local",
            ".env.example",
            "PROD.ENV.EXAMPLE",
            "env",
            ".envrc",
            "x.env.d/inside",
            "environment.py",
            "a\nb/.env",
        ] {
            let path = format!("/w/p/{name}");
            let guarded = hae_config::guarded_read(&path);
            let at = Path::new(&path);
            for (what, open) in [
                ("read", j.read(at, Kind::File)),
                ("write", j.write(at, Kind::File)),
                ("remove", j.remove(at, Kind::File)),
                ("link", j.link(at, Kind::File)),
            ] {
                assert_eq!(open, !guarded, "{what} {name}");
            }
            assert!(j.create(at) && j.change(at), "{name}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let odd = std::ffi::OsStr::from_bytes(b"/w/\xff/prod.env");
            assert!(!j.read(Path::new(odd), Kind::File));
        }
    }

    #[test]
    fn a_folder_with_such_a_name_is_as_any_other() {
        let j = judge(Vec::new());
        let venv = Path::new("/w/p/.env");
        assert!(j.read(venv, Kind::Folder) && j.remove(venv, Kind::Folder));
        // What it holds is closed by its folder's name, so the folder keeps that name.
        assert!(!j.remove(Path::new("/w/p/x.env.d"), Kind::Folder));
        // A link of that name is no content.
        assert!(j.remove(venv, Kind::Other));
    }

    #[test]
    fn the_last_rule_that_covers_a_file_decides() {
        let file = |path: &str, open| EnvRule {
            files: EnvFiles::File(path.into()),
            open,
        };
        let j = judge(vec![
            named("/w/app/*.env", true),
            named("/w/app/prod.env", false),
            file("/w/other/.env", true),
            file("/w/other/notes.txt", false),
        ]);
        for (path, open) in [
            ("/w/app/.env", true),
            ("/w/app/sub/dev.env", true),
            ("/w/app/.env.local", false),
            ("/w/app/prod.env", false),
            ("/w/other/.env", true),
            ("/w/other/sub/.env", false),
            ("/w/other/notes.txt", false),
        ] {
            assert_eq!(j.read(Path::new(path), Kind::File), open, "{path}");
        }
        // Yolo: no rule at all.
        assert!(Judge::new(Policy::default()).read(Path::new("/w/.env"), Kind::File));
    }

    #[test]
    fn the_engines_places_are_closed_as_the_profile_closes_them() {
        let j = judge(Vec::new());
        let p = Path::new;
        for closed in [
            "/d/model-keys",
            "/d/model-keys/k.json",
            "/d/catalog.key",
            "/d/team/t1/publish.key",
            "/tmp/tmux-1/default",
        ] {
            assert!(!j.read(p(closed), Kind::File), "{closed}");
            assert!(!j.write(p(closed), Kind::File), "{closed}");
            assert!(!j.create(p(closed)), "{closed}");
        }
        for seen in ["/d", "/d/team/t1/roster.json", "/c/hae.jsonc", "/d2/x"] {
            assert!(j.read(p(seen), Kind::File), "{seen}");
        }
        for (path, open) in [
            ("/c/hae.jsonc", false),
            ("/c", false),
            ("/c2", true),
            ("/d/team/t1/state.json", false),
            ("/d/team/t1/repo/a", true),
            ("/d/team/repo", false),
        ] {
            assert_eq!(j.write(p(path), Kind::File), open, "{path}");
            assert_eq!(j.create(p(path)), open, "{path}");
        }
        assert!(!j.remove(p("/home"), Kind::Folder) && !j.create(p("/home")));
        assert!(j.remove(p("/home/x"), Kind::Folder));
        assert!(!j.connect(p("/tmp/tmux-1/default")) && j.connect(p("/run/x")));
        assert!(SERVE_PORTS.len() == 16 && SERVE_PORTS.into_iter().all(|n| !j.port_open(n)));
        assert!(j.port_open(SERVE_PORTS.start() - 1) && j.port_open(SERVE_PORTS.end() + 1));
    }
}
