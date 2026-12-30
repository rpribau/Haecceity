//! Deterministic project extractors (§3.1, §3.3). Owner: KC2. `ExtractConfig`, `Language` and the
//! three function signatures are the contract (FROZEN SHAPE during the wave); every body here and
//! the submodules (`walk.rs`, `code.rs`, `lang.rs`, `markdown.rs`, `manifest.rs`, `config.rs`,
//! `git.rs`, `memory.rs`, `swiftpm.rs`, `buildfiles.rs`) are KC2's. Adding a grammar later is one package: a workspace and a
//! crate `Cargo.toml` line, one `Language` variant, its arm in `lang.rs`, and the config default.
//!
//! Evidence rules that make incremental batches correct against `Store::apply`:
//! - everything a file yields (its `File` node, symbols, headings, config keys, its `contains`,
//!   `defines`, `imports`, `references` edges) has `evidence.path` = that file, so
//!   `replaces_files` expires exactly what the file no longer says;
//! - `Package` nodes, `Package contains Module`, `Package contains Dependency` and `Dependency`
//!   nodes carry the manifest's path, and every manifest is re-extracted on each project walk
//!   (they are few), so the package structure is restated whole each time;
//! - `Module` and `DocArea` nodes carry their directory (never a file path); a directory that no
//!   longer holds files is expired through `Batch::expire`;
//! - `Commit` nodes and `touches` edges carry only the commit, so a file's re-extraction never
//!   expires its history.

mod buildfiles;
mod code;
mod config;
pub(crate) mod elsewhere;
pub mod git;
mod lang;
mod manifest;
mod markdown;
mod memory;
mod swiftpm;
mod walk;
pub use walk::{Walked, home_or_above};

use crate::types::{
    Batch, Derive, Evidence, FileSeen, KnowledgeError, NewEdge, NewNode, NodeKind, Origin,
    Relation, UnresolvedRef,
};
use hae_protocol::text::scrub;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

/// At most this many nodes come out of one file (F13); the rest are dropped and counted in the
/// `File` node's `extra.truncated`.
pub const MAX_NODES_PER_FILE: usize = 5_000;
/// At most this many refs and edges come out of one file (a bound on a hostile file's calls).
pub const MAX_REFS_PER_FILE: usize = 20_000;
/// The tree-sitter parse deadline per file (F13); a file that misses it is a `File` node only.
pub const PARSE_DEADLINE: Duration = Duration::from_millis(250);

/// A language the walk recognises. `Markdown` is read with `pulldown-cmark`, the others with
/// their tree-sitter grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Language {
    Rust,
    TypeScript,
    Tsx,
    JavaScript,
    Python,
    Go,
    Bash,
    Swift,
    C,
    Cpp,
    CSharp,
    Java,
    Kotlin,
    Ruby,
    Php,
    Markdown,
}

impl Language {
    /// The `knowledge.languages` name (`Tsx` is enabled by `"typescript"`).
    pub fn config_name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::TypeScript | Self::Tsx => "typescript",
            Self::JavaScript => "javascript",
            Self::Python => "python",
            Self::Go => "go",
            Self::Bash => "bash",
            Self::Swift => "swift",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::CSharp => "csharp",
            Self::Java => "java",
            Self::Kotlin => "kotlin",
            Self::Ruby => "ruby",
            Self::Php => "php",
            Self::Markdown => "markdown",
        }
    }

    /// By file extension (`rs`, `ts`/`mts`/`cts`, `tsx`, `js`/`mjs`/`cjs`/`jsx`, `py`, `go`,
    /// `sh`/`bash`, `swift`, `c`/`h`, `cc`/`cpp`/`cxx`/`c++`/`hpp`/`hh`/`hxx`/`h++`/`ipp`, `cs`,
    /// `java`, `kt`/`kts`, `rb`, `php`, `md`/`markdown`), and `Rakefile` and `Gemfile` by name. A `.h` is C here; the walk reads it as C++ when C++ includes it
    /// ([`Context::language`]).
    pub fn from_path(path: &Path) -> Option<Language> {
        if (path.file_name()).is_some_and(|n| n == "Rakefile" || n == "Gemfile") {
            return Some(Self::Ruby);
        }
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "rs" => Self::Rust,
            "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::Tsx,
            "js" | "mjs" | "cjs" | "jsx" => Self::JavaScript,
            "py" => Self::Python,
            "go" => Self::Go,
            "sh" | "bash" => Self::Bash,
            "swift" => Self::Swift,
            "c" | "h" => Self::C,
            "cc" | "cpp" | "cxx" | "c++" | "hpp" | "hh" | "hxx" | "h++" | "ipp" => Self::Cpp,
            "cs" => Self::CSharp,
            "java" => Self::Java,
            "kt" | "kts" => Self::Kotlin,
            "rb" => Self::Ruby,
            "php" => Self::Php,
            "md" | "markdown" => Self::Markdown,
            _ => return None,
        })
    }
}

/// The name stored in `FileSeen.language` and `extra.language` (`tsx` kept apart from `typescript`).
fn language_name(l: Language) -> &'static str {
    match l {
        Language::Tsx => "tsx",
        l => l.config_name(),
    }
}

/// What the walk reads (from `knowledge.*` after the project-layer rules, §5.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractConfig {
    /// The canonical project root; every path in a batch is relative to it, `/`-separated.
    pub root: PathBuf,
    pub languages: Vec<Language>,
    /// Extra globs the walk skips (relative to `root`).
    pub exclude: Vec<String>,
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub git: bool,
    /// Values `hae_protocol::text::scrub` hides.
    pub secrets: Vec<String>,
}

impl ExtractConfig {
    /// Whether the walk would accept `path` (project-relative): inside the root, not hidden,
    /// not ignored by `.gitignore` (also without `.git`, F13), not `target/`, `node_modules/`,
    /// `.git/` or an `exclude` glob. The engine makes a `File` node of a trace path only when
    /// this is true (F10). Also refused: a symlink, and a file over `max_file_bytes`.
    pub fn accepts(&self, path: &str) -> bool {
        walk::accepts(self, path)
    }

    /// The language of `path` when it is enabled in `languages`.
    fn language(&self, path: &str) -> Option<Language> {
        Language::from_path(Path::new(path)).filter(|l| self.languages.contains(l))
    }

    fn scrub(&self, text: &str) -> String {
        scrub(text, &self.secrets)
    }
}

/// The whole project: changed files re-extracted (`replaces_files`), unchanged ones in
/// `seen_files`, vanished ones in `gone_files`, git commits when `cfg.git`. Sorted.
pub fn extract_project(cfg: &ExtractConfig, known: &[FileSeen]) -> Result<Batch, KnowledgeError> {
    extract_project_with(cfg, known, &|_, _| {})
}

/// [`extract_project`], reporting the files it reads (V0.3.1 §5.3, FR1): `(0, total)` after the
/// walk and the changed-file filter, then `(done, total)` after each of those files (parsed,
/// skipped for size or failed), so `done` ends at `total`. `total` counts the files whose size
/// or mtime changed (or that are new, or read with another language); an unchanged manifest is
/// re-read without being counted, so a build with nothing changed reports `(0, 0)` only.
pub fn extract_project_with(
    cfg: &ExtractConfig,
    known: &[FileSeen],
    progress: &dyn Fn(u64, u64),
) -> Result<Batch, KnowledgeError> {
    if !cfg.root.is_dir() {
        return Err(KnowledgeError::Invalid(format!(
            "project root {} is not a directory",
            cfg.root.display()
        )));
    }
    let files = walk::walk(cfg);
    let mut batch = project(cfg, &files, known, progress);
    if cfg.git {
        let walked: HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
        git::commits(cfg, &walked, &mut batch);
    }
    Ok(finish(batch))
}

/// The project's files as the walk of a build finds them, sorted by path, whatever their size (a
/// picture or a log is not in the map and can be attached): names, sizes and times, nothing read.
pub fn project_files(cfg: &ExtractConfig) -> Vec<Walked> {
    walk::walk(&ExtractConfig {
        max_file_bytes: u64::MAX,
        ..cfg.clone()
    })
}

/// The git history only, as [`extract_project`] reads it: a work record names the commits made
/// up to now, not up to the last build (T98-004). Empty with `cfg.git` off.
pub fn extract_history(cfg: &ExtractConfig) -> Batch {
    let mut batch = Batch::default();
    if cfg.git {
        let files = walk::walk(cfg);
        let walked: HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
        git::commits(cfg, &walked, &mut batch);
    }
    finish(batch)
}

/// The named project-relative paths only (after a tool call changed them). Sorted. A path the
/// walk would refuse is skipped (a refused path that was known is reported gone); a manifest
/// among them re-walks the project (the package structure is restated whole, see the module
/// comment), without git.
pub fn extract_files(cfg: &ExtractConfig, paths: &[String], known: &[FileSeen]) -> Batch {
    let known_map: HashMap<&str, &FileSeen> = known.iter().map(|f| (f.path.as_str(), f)).collect();
    let mut batch = Batch::default();
    let mut todo: Vec<walk::Walked> = Vec::new();
    for raw in paths {
        let Some(rel) = walk::relative(cfg, raw) else {
            continue;
        };
        let full = cfg.root.join(&rel);
        let meta = std::fs::symlink_metadata(&full);
        let regular = meta.as_ref().is_ok_and(|m| m.is_file());
        if !regular || !cfg.accepts(&rel) {
            if known_map.contains_key(rel.as_str()) {
                batch.gone_files.push(rel);
            }
            continue;
        }
        if manifest::is_manifest(&rel) {
            return extract_project_inner(cfg, known);
        }
        let meta = meta.expect("checked");
        todo.push(walk::Walked {
            path: rel,
            bytes: meta.len(),
            mtime: walk::mtime(&meta),
        });
    }
    let ctx = Context::nearby(cfg, &todo, known);
    for f in &todo {
        file_with_hierarchy(cfg, &ctx, f, &known_map, &mut batch);
    }
    finish(batch)
}

/// `MEMORY.md` and `USER.md` of `dir` (the memory folder) and `learned` (the project's
/// `.hae/learned.md`, when it exists) as `MemoryEntry` nodes keyed by hash. Sorted.
pub fn extract_memory(dir: &Path, learned: Option<&Path>, secrets: &[String], now: u64) -> Batch {
    finish(memory::extract_memory_entries(dir, learned, secrets, now))
}

fn extract_project_inner(cfg: &ExtractConfig, known: &[FileSeen]) -> Batch {
    let files = walk::walk(cfg);
    finish(project(cfg, &files, known, &|_, _| {}))
}

/// What every file extraction can look up: packages by directory, the set of paths that exist as
/// `File` nodes (imports and links only point at those).
pub(crate) struct Context {
    /// Manifests by directory (`.` for the root), parsed.
    manifests: BTreeMap<String, manifest::Manifest>,
    /// Paths that are (or will be) live `File` nodes; `None`: ask the disk and `accepts`.
    walked: Option<HashSet<String>>,
    /// The Java and Kotlin files by name (`Flame.java`), for their imports.
    jvm: HashMap<String, Vec<String>>,
    /// How `.h` files are read (C unless C++ includes them, [`Context::language`]).
    headers: Headers,
    /// The symbol keys of each header a C/C++ definition looked at (read once per extraction).
    decls: RefCell<HashMap<String, Rc<HashSet<String>>>>,
}

/// The `.java` and `.kt` files of `paths` by file name.
fn jvm_files<'p>(paths: impl Iterator<Item = &'p str>) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for p in paths.filter(|p| p.ends_with(".java") || p.ends_with(".kt")) {
        let name = p.rsplit('/').next().unwrap_or(p);
        out.entry(name.to_owned()).or_default().push(p.to_owned());
    }
    out
}

/// Which `.h` files are C++: all of them when the project has C++ sources and no C source;
/// those a C++ file includes when it has both; none otherwise.
#[derive(Default)]
struct Headers {
    all_cpp: bool,
    cpp: HashSet<String>,
}

fn is_header(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("h"))
}

impl Headers {
    /// From the walk: in a project with both C and C++ sources, the `#include` lines of the C++
    /// files are read (text only, no parse) to find the headers they include.
    fn of_walk(cfg: &ExtractConfig, files: &[walk::Walked], walked: &HashSet<String>) -> Self {
        let lang = |p: &str| Language::from_path(Path::new(p));
        let has_c =
            (files.iter()).any(|f| lang(&f.path) == Some(Language::C) && !is_header(&f.path));
        let has_cpp = files.iter().any(|f| lang(&f.path) == Some(Language::Cpp));
        let mut out = Headers {
            all_cpp: has_cpp && !has_c,
            cpp: HashSet::new(),
        };
        if !(has_c && has_cpp && files.iter().any(|f| is_header(&f.path))) {
            return out;
        }
        for f in files
            .iter()
            .filter(|f| lang(&f.path) == Some(Language::Cpp))
        {
            let Some(text) = read_text(cfg, &f.path) else {
                continue;
            };
            let dir = parent(&f.path);
            for spec in include_lines(&text) {
                let found = include_candidates(&dir, &spec)
                    .into_iter()
                    .find(|c| walked.contains(c));
                if let Some(h) = found.filter(|h| is_header(h)) {
                    out.cpp.insert(h);
                }
            }
        }
        out
    }

    /// For a few files: what the store recorded (a header read as C++ stays C++).
    fn of_known(known: &[FileSeen]) -> Self {
        let lang = |l: &str| {
            known
                .iter()
                .any(|f| f.language.as_deref() == Some(l) && !is_header(&f.path))
        };
        Headers {
            all_cpp: lang("cpp") && !lang("c"),
            cpp: (known.iter())
                .filter(|f| is_header(&f.path) && f.language.as_deref() == Some("cpp"))
                .map(|f| f.path.clone())
                .collect(),
        }
    }
}

/// The `#include` specs of a C/C++ text, by its lines (quotes and brackets removed).
fn include_lines(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let rest = l.trim_start().strip_prefix('#')?.trim_start();
            let rest = rest.strip_prefix("include")?.trim();
            let close = match rest.chars().next()? {
                '"' => '"',
                '<' => '>',
                _ => return None,
            };
            let spec = rest[1..].split(close).next()?.trim();
            (!spec.is_empty()).then(|| spec.to_owned())
        })
        .collect()
}

/// Where `#include "spec"` (or `<spec>`) may be in the project: beside the file, then in each
/// ancestor folder and its `include/` folder, nearest first.
pub(crate) fn include_candidates(dir: &str, spec: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut at = dir.to_owned();
    loop {
        out.extend(resolve_rel(&at, spec));
        out.extend(resolve_rel(&join(&at, "include"), spec));
        if at == "." {
            break;
        }
        at = parent(&at);
    }
    let mut seen = HashSet::new();
    out.retain(|c| seen.insert(c.clone()));
    out
}

impl Context {
    pub(crate) fn new(
        manifests: BTreeMap<String, manifest::Manifest>,
        walked: Option<HashSet<String>>,
    ) -> Self {
        Self {
            manifests,
            jvm: jvm_files(walked.iter().flatten().map(String::as_str)),
            walked,
            headers: Headers::default(),
            decls: RefCell::default(),
        }
    }

    /// The language `path` is read with: [`ExtractConfig`]'s, except that a `.h` is C++ when
    /// [`Headers`] says so, and a header whose language is turned off is read as the other one.
    pub(crate) fn language(&self, cfg: &ExtractConfig, path: &str) -> Option<Language> {
        let l = Language::from_path(Path::new(path))?;
        if l != Language::C || !is_header(path) {
            return cfg.languages.contains(&l).then_some(l);
        }
        let cpp = self.headers.all_cpp || self.headers.cpp.contains(path);
        let (want, other) = if cpp {
            (Language::Cpp, Language::C)
        } else {
            (Language::C, Language::Cpp)
        };
        [want, other]
            .into_iter()
            .find(|l| cfg.languages.contains(l))
    }

    /// For a few files: the manifests on their ancestor directories, read from disk.
    fn nearby(cfg: &ExtractConfig, files: &[walk::Walked], known: &[FileSeen]) -> Self {
        let mut manifests = BTreeMap::new();
        let mut dirs: BTreeSet<String> = BTreeSet::new();
        for f in files {
            let mut dir = parent(&f.path);
            loop {
                dirs.insert(dir.clone());
                if dir == "." {
                    break;
                }
                dir = parent(&dir);
            }
        }
        for dir in dirs {
            let Ok(entries) = std::fs::read_dir(cfg.root.join(&dir)) else {
                continue;
            };
            let mut names: Vec<String> = (entries.flatten())
                .filter_map(|e| e.file_name().into_string().ok())
                .map(|n| join(&dir, &n))
                .filter(|rel| manifest::is_manifest(rel))
                .collect();
            names.sort();
            for rel in names {
                if !cfg.accepts(&rel) {
                    continue;
                }
                if let Some(text) = read_text(cfg, &rel) {
                    let mtime =
                        std::fs::metadata(cfg.root.join(&rel)).map_or(0, |m| walk::mtime(&m));
                    insert_manifest(&mut manifests, manifest::parse(&rel, &text, mtime));
                }
            }
        }
        root_package(cfg, &mut manifests, files);
        let mut ctx = Self::new(manifests, None);
        ctx.headers = Headers::of_known(known);
        ctx.jvm = jvm_files((known.iter()).map(|f| f.path.as_str()));
        ctx
    }

    /// The project file of the Java or Kotlin type `parts` (`["a", "b", "C"]`): `a/b/C.java` or
    /// `a/b/C.kt` in any source folder, the one that shares the most folders with `from` first.
    pub(crate) fn jvm_file(
        &self,
        cfg: &ExtractConfig,
        from: &str,
        parts: &[&str],
    ) -> Option<String> {
        let rel = parts.join("/");
        let near = |p: &str| {
            (p.split('/')
                .zip(from.split('/'))
                .take_while(|(a, b)| a == b))
            .count()
        };
        ["java", "kt"]
            .iter()
            .flat_map(|ext| {
                let rel = format!("{rel}.{ext}");
                let named = self.jvm.get(rel.rsplit('/').next().unwrap_or(&rel));
                (named.into_iter().flatten()).filter(move |p| {
                    (p.strip_suffix(rel.as_str())).is_some_and(|r| r.is_empty() || r.ends_with('/'))
                })
            })
            .filter(|p| self.exists(cfg, p))
            .min_by_key(|p| (std::cmp::Reverse(near(p)), (*p).clone()))
            .cloned()
    }

    /// Whether `rel` is a `File` node (in this walk, or on disk and accepted).
    pub(crate) fn exists(&self, cfg: &ExtractConfig, rel: &str) -> bool {
        match &self.walked {
            Some(set) => set.contains(rel),
            None => {
                std::fs::symlink_metadata(cfg.root.join(rel)).is_ok_and(|m| m.is_file())
                    && cfg.accepts(rel)
            }
        }
    }

    /// The package that owns `path`: the manifest with a `[package]` (or equivalent) whose
    /// directory is the longest prefix (§3.1).
    pub(crate) fn package_of(&self, path: &str) -> Option<&manifest::Manifest> {
        package_in(&self.manifests, path)
    }

    /// The dependency names declared for `ecosystem` by every manifest on `path`'s ancestors.
    pub(crate) fn deps_of(&self, path: &str, ecosystem: &str) -> Vec<&manifest::Dep> {
        let mut out = Vec::new();
        let mut dir = parent(path);
        loop {
            if let Some(m) = self.manifests.get(&dir) {
                out.extend(m.deps.iter().filter(|d| d.ecosystem == ecosystem));
            }
            if dir == "." {
                return out;
            }
            dir = parent(&dir);
        }
    }
}

fn package_in<'a>(
    manifests: &'a BTreeMap<String, manifest::Manifest>,
    path: &str,
) -> Option<&'a manifest::Manifest> {
    let mut dir = parent(path);
    loop {
        if let Some(m) = manifests.get(&dir).filter(|m| m.package.is_some()) {
            return Some(m);
        }
        if dir == "." {
            return None;
        }
        dir = parent(&dir);
    }
}

/// The project root as a package of its own when code (a file of an enabled language other
/// than Markdown) lies outside every package: a project with no manifest, an Xcode project
/// without `Package.swift`, or scripts beside a Cargo workspace's members. Level 0 holds
/// packages, so without it that code would be off the map. Named after the project folder, it
/// contains the modules no manifest covers. A root manifest without a package (a Cargo
/// workspace) becomes that package; otherwise the package has no manifest and its evidence is
/// the root folder, as a `Module`'s is. A project fully covered by manifests is unchanged.
fn root_package(
    cfg: &ExtractConfig,
    manifests: &mut BTreeMap<String, manifest::Manifest>,
    files: &[walk::Walked],
) {
    let uncovered = (files.iter())
        .filter(|f| {
            cfg.language(&f.path)
                .is_some_and(|l| l != Language::Markdown)
        })
        .filter(|f| package_in(manifests, &f.path).is_none())
        .map(|f| f.mtime)
        .min();
    let Some(mtime) = uncovered else { return };
    let root = manifests
        .entry(".".to_owned())
        .or_insert_with(|| manifest::Manifest {
            path: ".".to_owned(),
            dir: ".".to_owned(),
            mtime,
            ..manifest::Manifest::default()
        });
    root.package = Some((String::new(), String::new()));
}

/// A parsed manifest, and each of its Swift targets, into `map` by directory (two manifests in
/// one directory merge).
fn insert_manifest(map: &mut BTreeMap<String, manifest::Manifest>, mut m: manifest::Manifest) {
    for t in std::mem::take(&mut m.targets) {
        insert_manifest(map, t);
    }
    match map.get_mut(&m.dir) {
        Some(slot) => slot.merge(m),
        None => {
            map.insert(m.dir.clone(), m);
        }
    }
}

/// The project walk without git: compare, extract, restate the hierarchy, expire empty dirs.
fn project(
    cfg: &ExtractConfig,
    files: &[walk::Walked],
    known: &[FileSeen],
    progress: &dyn Fn(u64, u64),
) -> Batch {
    let known_map: HashMap<&str, &FileSeen> = known.iter().map(|f| (f.path.as_str(), f)).collect();
    let mut batch = Batch::default();
    let mut manifests: BTreeMap<String, manifest::Manifest> = BTreeMap::new();
    for f in files.iter().filter(|f| manifest::is_manifest(&f.path)) {
        if let Some(text) = read_text(cfg, &f.path) {
            insert_manifest(&mut manifests, manifest::parse(&f.path, &text, f.mtime));
        }
    }
    root_package(cfg, &mut manifests, files);
    // A root package with no manifest that is no longer needed (its manifest-less code moved
    // into packages or went away); one from a manifest expires with that manifest's restatement.
    if !manifests.contains_key(".") {
        batch.expire.push("pkg:.".to_owned());
    }
    let walked: HashSet<String> = files.iter().map(|f| f.path.clone()).collect();
    let headers = Headers::of_walk(cfg, files, &walked);
    let mut ctx = Context::new(manifests, Some(walked));
    ctx.headers = headers;
    // Directories and their earliest mtime: the `Module`s and `DocArea`s of this walk.
    let mut modules: BTreeMap<String, u64> = BTreeMap::new();
    let mut doc_areas: BTreeMap<String, u64> = BTreeMap::new();
    for f in files {
        let dir = parent(&f.path);
        let m = modules.entry(dir.clone()).or_insert(f.mtime);
        *m = (*m).min(f.mtime);
        if cfg.language(&f.path) == Some(Language::Markdown) {
            let d = doc_areas.entry(dir).or_insert(f.mtime);
            *d = (*d).min(f.mtime);
        }
    }
    let counted: Vec<bool> = (files.iter())
        .map(|f| unchanged(cfg, &ctx, f, &known_map).is_none())
        .collect();
    let total = counted.iter().filter(|c| **c).count() as u64;
    progress(0, total);
    let mut done = 0;
    for (f, counted) in files.iter().zip(counted) {
        let is_manifest = manifest::is_manifest(&f.path);
        file_extract(cfg, &ctx, f, &known_map, is_manifest, &mut batch);
        if counted {
            done += 1;
            progress(done, total);
        }
    }
    for (dir, mtime) in &modules {
        module_nodes(cfg, &ctx, dir, *mtime, &mut batch);
    }
    for (dir, mtime) in &doc_areas {
        batch.nodes.push(doc_area_node(cfg, dir, *mtime));
    }
    for m in ctx.manifests.values() {
        manifest_nodes(cfg, m, &ctx.manifests, &mut batch);
    }
    // The fixture and example projects under one level-0 node (A-K1): the packages here (their
    // edge restated with the manifest, like the package), the document areas by the derive.
    let example_packages: Vec<&manifest::Manifest> = (ctx.manifests.values())
        .filter(|m| m.package.is_some() && is_example(&m.dir))
        .collect();
    let example_areas = doc_areas.keys().any(|d| is_example(d));
    if example_packages.is_empty() && !example_areas {
        batch.expire.push(EXAMPLES.to_owned());
    } else {
        batch.nodes.push(examples_node());
        for m in example_packages {
            batch.edges.push(det_edge(
                EXAMPLES,
                &m.key(),
                Relation::Contains,
                "walk",
                path_evidence(&m.path, None, None),
                m.mtime,
            ));
        }
    }
    batch.derive.push(Derive::DocAreas);
    // Vanished files and directories (memory files are absolute or hidden: never walked here).
    let walked: HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let mut old_dirs: BTreeSet<String> = BTreeSet::new();
    for k in known.iter().filter(|k| walk::walkable_shape(&k.path)) {
        if !walked.contains(k.path.as_str()) {
            batch.gone_files.push(k.path.clone());
        }
        let mut dir = parent(&k.path);
        loop {
            old_dirs.insert(dir.clone());
            if dir == "." {
                break;
            }
            dir = parent(&dir);
        }
    }
    for dir in old_dirs {
        if !modules.contains_key(&dir) {
            batch.expire.push(format!("mod:{dir}"));
        }
        if !doc_areas.contains_key(&dir) {
            batch.expire.push(format!("docarea:{dir}"));
        }
    }
    batch
}

/// One file in `extract_files`: the file itself plus the hierarchy above it (its `Module`, the
/// `Package contains Module` edge, the `Package` node, its `DocArea`).
fn file_with_hierarchy(
    cfg: &ExtractConfig,
    ctx: &Context,
    f: &walk::Walked,
    known: &HashMap<&str, &FileSeen>,
    batch: &mut Batch,
) {
    file_extract(cfg, ctx, f, known, false, batch);
    let dir = parent(&f.path);
    module_nodes(cfg, ctx, &dir, f.mtime, batch);
    if let Some(m) = ctx.package_of(&f.path) {
        batch.nodes.push(package_node(cfg, m));
    }
    if cfg.language(&f.path) == Some(Language::Markdown) {
        batch.nodes.push(doc_area_node(cfg, &dir, f.mtime));
        if is_example(&dir) {
            batch.nodes.push(examples_node());
        }
        if !batch.derive.contains(&Derive::DocAreas) {
            batch.derive.push(Derive::DocAreas);
        }
    }
}

/// The key of the fixtures-and-examples node (A-K1).
pub const EXAMPLES: &str = "examples:.";
/// The key of the node that contains the commits (A-K6).
pub const HISTORY: &str = "history:.";

fn examples_node() -> NewNode {
    det_node(
        EXAMPLES,
        NodeKind::Examples,
        "Fixtures and examples",
        "",
        "walk",
        Evidence::default(),
        0,
        serde_json::json!({}),
    )
}

/// A folder of fixture or example projects (A-K1): a `tests`, `test`, `fixtures`, `fixture`,
/// `testdata`, `examples`, `example`, `__tests__` or `__fixtures__` folder on the way, an
/// `eval/**/starter` folder, or `bench/verify`. Packages and document areas there go under
/// `examples:.` instead of the top level.
pub fn is_example(dir: &str) -> bool {
    let parts: Vec<&str> = dir.split('/').collect();
    parts.iter().any(|p| {
        matches!(
            *p,
            "tests"
                | "test"
                | "fixtures"
                | "fixture"
                | "testdata"
                | "examples"
                | "example"
                | "__tests__"
                | "__fixtures__"
        )
    }) || (parts.first() == Some(&"eval") && parts.contains(&"starter"))
        || dir == "bench/verify"
        || dir.starts_with("bench/verify/")
}

/// Where the document area of `dir` sits (A-K4, `Derive::DocAreas`): the key of the area of
/// its nearest ancestor folder among `areas` with the same [`is_example`], else `examples:.`
/// for a fixture area, else `None` (a top-level area). The project root's own area (its
/// README) holds no other area: it would make every document one area.
pub fn doc_area_parent(dir: &str, areas: &std::collections::HashSet<&str>) -> Option<String> {
    let example = is_example(dir);
    let mut at = dir.to_owned();
    while at != "." {
        at = parent(&at);
        if at != "." && areas.contains(at.as_str()) && is_example(&at) == example {
            return Some(format!("docarea:{at}"));
        }
    }
    example.then(|| EXAMPLES.to_owned())
}

/// Compare with the cache (size and mtime, then the hash, F14) and extract a changed file.
/// `force` re-extracts even an unchanged file (manifests on a project walk).
fn file_extract(
    cfg: &ExtractConfig,
    ctx: &Context,
    f: &walk::Walked,
    known: &HashMap<&str, &FileSeen>,
    force: bool,
    batch: &mut Batch,
) {
    let language = ctx.language(cfg, &f.path);
    let old = known
        .get(f.path.as_str())
        .filter(|o| o.language.as_deref() == language.map(language_name));
    if !force && let Some(old) = unchanged(cfg, ctx, f, known) {
        batch.seen_files.push(old.clone());
        return;
    }
    // T90-002: opened once; a file that is, as opened, outside the project is not read.
    let Ok((_, bytes)) = hae_config::opened::read_in(&cfg.root, &cfg.root.join(&f.path)) else {
        return;
    };
    // The file may have grown since the walk measured it.
    if bytes.len() as u64 > cfg.max_file_bytes {
        return;
    }
    let seen = FileSeen {
        path: f.path.clone(),
        sha256: format!("{:x}", Sha256::digest(&bytes)),
        bytes: bytes.len() as u64,
        mtime: f.mtime,
        language: language.map(|l| language_name(l).to_owned()),
    };
    if !force && old.is_some_and(|o| o.sha256 == seen.sha256) {
        batch.seen_files.push(seen);
        return;
    }
    let mut out = FileOut::new(cfg, &f.path, f.mtime);
    let text = std::str::from_utf8(&bytes)
        .ok()
        .filter(|t| !t.contains('\0'));
    out.binary = text.is_none();
    out.generated = text.is_some_and(|t| is_generated(&f.path, t));
    match (language, text) {
        (Some(Language::Markdown), Some(text)) => markdown::extract(cfg, ctx, text, &mut out),
        (Some(l), Some(text)) => code::extract(cfg, ctx, l, text, PARSE_DEADLINE, &mut out),
        _ => {}
    }
    if let Some(text) = text {
        if manifest::is_manifest(&f.path) {
            manifest_file_edges(&manifest::parse(&f.path, text, f.mtime), &mut out);
        }
        if config::is_config(&f.path) {
            config::extract(ctx, text, &mut out);
        }
    }
    out.finish(language, batch);
    batch.replaces_files.push(seen);
}

/// What the store already has of `f` when its size and mtime are unchanged, read with the same
/// language (a file read with another language before, one added since or turned on or off, is
/// extracted again even when unchanged).
fn unchanged<'a>(
    cfg: &ExtractConfig,
    ctx: &Context,
    f: &walk::Walked,
    known: &HashMap<&str, &'a FileSeen>,
) -> Option<&'a FileSeen> {
    let language = ctx.language(cfg, &f.path);
    known
        .get(f.path.as_str())
        .copied()
        .filter(|o| o.language.as_deref() == language.map(language_name))
        .filter(|o| o.bytes == f.bytes && o.mtime == f.mtime)
}

/// The `Module` of `dir` and its `Package contains Module` edge.
fn module_nodes(cfg: &ExtractConfig, ctx: &Context, dir: &str, mtime: u64, batch: &mut Batch) {
    let key = format!("mod:{dir}");
    batch.nodes.push(det_node(
        &key,
        NodeKind::Module,
        &cfg.scrub(&dir_label(cfg, dir)),
        "",
        "walk",
        Evidence {
            path: Some(dir.to_owned()),
            ..Evidence::default()
        },
        mtime,
        serde_json::json!({}),
    ));
    if let Some(m) = ctx.package_of(&join(dir, "_")) {
        batch.edges.push(det_edge(
            &m.key(),
            &key,
            Relation::Contains,
            "walk",
            path_evidence(&m.path, None, None),
            mtime,
        ));
    }
}

fn doc_area_node(cfg: &ExtractConfig, dir: &str, mtime: u64) -> NewNode {
    det_node(
        &format!("docarea:{dir}"),
        NodeKind::DocArea,
        &cfg.scrub(&dir_label(cfg, dir)),
        "",
        "walk",
        Evidence {
            path: Some(dir.to_owned()),
            ..Evidence::default()
        },
        mtime,
        serde_json::json!({}),
    )
}

fn package_node(cfg: &ExtractConfig, m: &manifest::Manifest) -> NewNode {
    let (name, description) = m.package.clone().unwrap_or_default();
    let label = if name.is_empty() {
        dir_label(cfg, &m.dir)
    } else {
        name
    };
    det_node(
        &m.key(),
        NodeKind::Package,
        &cap(&cfg.scrub(&label), 100),
        &cap(&cfg.scrub(&description), 300),
        "config",
        path_evidence(&m.path, None, None),
        m.mtime,
        serde_json::json!({ "ecosystem": m.ecosystem }),
    )
}

/// A manifest's `Package`, its `Dependency` nodes and `Package contains` edges (project walk).
fn manifest_nodes(
    cfg: &ExtractConfig,
    m: &manifest::Manifest,
    all: &BTreeMap<String, manifest::Manifest>,
    batch: &mut Batch,
) {
    for d in &m.deps {
        batch.nodes.push(dep_node(cfg, m, d));
    }
    if m.package.is_none() {
        return;
    }
    batch.nodes.push(package_node(cfg, m));
    for d in &m.deps {
        batch.edges.push(det_edge(
            &m.key(),
            &d.key(),
            Relation::Contains,
            "config",
            path_evidence(&m.path, None, None),
            m.mtime,
        ));
    }
    // A link to a package this walk does not have (a `.sln` entry or `ProjectReference` to a
    // missing project) is left out rather than pointing at nothing.
    let exists = |key: &str| {
        (key.strip_prefix("pkg:")).is_some_and(|d| all.get(d).is_some_and(|t| t.package.is_some()))
    };
    for (relation, key) in m.links.iter().filter(|(_, k)| *k != m.key() && exists(k)) {
        batch.edges.push(det_edge(
            &m.key(),
            key,
            *relation,
            "config",
            path_evidence(&m.path, None, None),
            m.mtime,
        ));
    }
}

fn dep_node(cfg: &ExtractConfig, m: &manifest::Manifest, d: &manifest::Dep) -> NewNode {
    det_node(
        &d.key(),
        NodeKind::Dependency,
        &cap(&cfg.scrub(&d.name), 100),
        &cap(&cfg.scrub(&d.version), 100),
        "config",
        path_evidence(&m.path, None, None),
        m.mtime,
        serde_json::json!({ "ecosystem": d.ecosystem }),
    )
}

/// `File imports Dependency` for each dependency a manifest file declares.
fn manifest_file_edges(m: &manifest::Manifest, out: &mut FileOut) {
    for d in &m.deps {
        let file = out.file_key();
        out.edge(&file, &d.key(), Relation::Imports, "config", None);
    }
}

/// Everything one file yields, bounded (F13).
pub(crate) struct FileOut<'a> {
    pub(crate) cfg: &'a ExtractConfig,
    pub(crate) path: String,
    pub(crate) mtime: u64,
    nodes: Vec<NewNode>,
    edges: Vec<NewEdge>,
    refs: Vec<UnresolvedRef>,
    keys: HashSet<String>,
    truncated: u64,
    timeout: bool,
    /// Not UTF-8 text, or holds a NUL (A-K5).
    binary: bool,
    /// A lock file, a bundle, a snapshot, generated code (A-K5; see [`is_generated`]).
    generated: bool,
    /// The `#include` specs of a C/C++ file (its definitions are linked to their declarations).
    pub(crate) includes: Vec<String>,
}

impl<'a> FileOut<'a> {
    pub(crate) fn new(cfg: &'a ExtractConfig, path: &str, mtime: u64) -> Self {
        Self {
            cfg,
            path: path.to_owned(),
            mtime,
            nodes: Vec::new(),
            edges: Vec::new(),
            refs: Vec::new(),
            keys: HashSet::new(),
            truncated: 0,
            timeout: false,
            binary: false,
            generated: false,
            includes: Vec::new(),
        }
    }

    /// The keys of the symbols made so far.
    pub(crate) fn symbol_keys(&self) -> HashSet<String> {
        (self.nodes.iter())
            .filter(|n| n.kind == NodeKind::Symbol)
            .map(|n| n.key.clone())
            .collect()
    }

    pub(crate) fn file_key(&self) -> String {
        format!("file:{}", self.path)
    }

    pub(crate) fn has_key(&self, key: &str) -> bool {
        self.keys.contains(key)
    }

    pub(crate) fn timed_out(&mut self) {
        self.timeout = true;
    }

    /// A node of this file (evidence path = the file); `false` when the cap dropped it or the
    /// key is already taken.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn node(
        &mut self,
        key: String,
        kind: NodeKind,
        label: &str,
        text: &str,
        source: &str,
        lines: Option<(u32, u32)>,
        extra: serde_json::Value,
    ) -> bool {
        if self.keys.contains(&key) {
            return false;
        }
        if self.nodes.len() >= MAX_NODES_PER_FILE {
            self.truncated += 1;
            return false;
        }
        let node = det_node(
            &key,
            kind,
            &self.cfg.scrub(label),
            &self.cfg.scrub(text),
            source,
            path_evidence(&self.path, lines.map(|l| l.0), lines.map(|l| l.1)),
            self.mtime,
            extra,
        );
        self.keys.insert(key);
        self.nodes.push(node);
        true
    }

    /// An edge with evidence path = the file, at `line` when given.
    pub(crate) fn edge(
        &mut self,
        src: &str,
        dst: &str,
        relation: Relation,
        source: &str,
        line: Option<u32>,
    ) {
        if self.edges.len() >= MAX_REFS_PER_FILE {
            return;
        }
        self.edges.push(det_edge(
            src,
            dst,
            relation,
            source,
            path_evidence(&self.path, line, line),
            self.mtime,
        ));
    }

    pub(crate) fn reference(&mut self, src: &str, name: &str, relation: Relation, line: u32) {
        if self.refs.len() >= MAX_REFS_PER_FILE {
            return;
        }
        self.refs.push(UnresolvedRef {
            src_key: src.to_owned(),
            name: name.to_owned(),
            relation,
            start: line,
            end: line,
        });
    }

    /// The `File` node (with `truncated`/`timeout`), `Module contains File`, then the rest.
    fn finish(self, language: Option<Language>, batch: &mut Batch) {
        let mut extra = serde_json::Map::new();
        if let Some(l) = language {
            extra.insert("language".into(), language_name(l).into());
        }
        if self.truncated > 0 {
            extra.insert("truncated".into(), self.truncated.into());
        }
        if self.timeout {
            extra.insert("timeout".into(), true.into());
        }
        if self.binary {
            extra.insert("binary".into(), true.into());
        }
        if self.generated {
            extra.insert("generated".into(), true.into());
        }
        let file = self.file_key();
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        batch.nodes.push(det_node(
            &file,
            NodeKind::File,
            &self.cfg.scrub(name),
            "",
            "walk",
            path_evidence(&self.path, None, None),
            self.mtime,
            serde_json::Value::Object(extra),
        ));
        batch.edges.push(det_edge(
            &format!("mod:{}", parent(&self.path)),
            &file,
            Relation::Contains,
            "walk",
            path_evidence(&self.path, None, None),
            self.mtime,
        ));
        batch.nodes.extend(self.nodes);
        batch.edges.extend(self.edges);
        batch.refs.extend(self.refs);
    }
}

/// A nesting edge's evidence (`Derive::DocAreas`): the child area's folder.
pub(crate) fn nest_evidence(child: &str) -> Evidence {
    Evidence {
        path: child.strip_prefix("docarea:").map(str::to_owned),
        ..Evidence::default()
    }
}

/// A file a tool wrote, not a person (A-K5): a lock file, a minified file, a source map, a
/// snapshot, a file under a `gen` or `generated` folder, a file whose head says it is generated,
/// or whose first line is over 2 000 characters (a bundle). Still a `File` node; only `find`
/// leaves it out unless files are asked for.
pub(crate) fn is_generated(path: &str, text: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let locks = [
        "Cargo.lock",
        "package-lock.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "go.sum",
        "poetry.lock",
        "uv.lock",
    ];
    if locks.contains(&name)
        || name.contains(".min.")
        || [".map", ".snap", ".lock"].iter().any(|e| name.ends_with(e))
        || path
            .split('/')
            .any(|p| p == "gen" || p == "generated" || p == "__generated__")
    {
        return true;
    }
    let head: String = text.chars().take(600).collect::<String>().to_lowercase();
    [
        "@generated",
        "do not edit",
        "automatically generated",
        "auto-generated",
        "code generated",
    ]
    .iter()
    .any(|m| head.contains(m))
        || text.lines().next().is_some_and(|l| l.len() > 2_000)
}

/// Dedupe (first node per key, first edge per identity, first ref per identity) and sort.
fn finish(mut batch: Batch) -> Batch {
    let mut keys = HashSet::new();
    batch.nodes.retain(|n| keys.insert(n.key.clone()));
    let mut edges = HashSet::new();
    batch.edges.retain(|e| {
        edges.insert((
            e.src_key.clone(),
            e.dst_key.clone(),
            e.relation,
            e.evidence.identity(),
        ))
    });
    let mut refs = HashSet::new();
    batch
        .refs
        .retain(|r| refs.insert((r.src_key.clone(), r.name.clone(), r.relation, r.start)));
    let mut seen = HashSet::new();
    batch.seen_files.retain(|f| seen.insert(f.path.clone()));
    let mut replaced = HashSet::new();
    batch
        .replaces_files
        .retain(|f| replaced.insert(f.path.clone()));
    batch.sort();
    batch
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn det_node(
    key: &str,
    kind: NodeKind,
    label: &str,
    text: &str,
    source: &str,
    evidence: Evidence,
    valid_from: u64,
    extra: serde_json::Value,
) -> NewNode {
    NewNode {
        key: key.to_owned(),
        kind,
        label: label.to_owned(),
        text: text.to_owned(),
        origin: Origin::Det,
        source: source.to_owned(),
        confidence: 1.0,
        evidence,
        valid_from,
        extra,
        trust: crate::Trust::Structural,
        author: None,
        packet: None,
    }
}

pub(crate) fn det_edge(
    src: &str,
    dst: &str,
    relation: Relation,
    source: &str,
    evidence: Evidence,
    valid_from: u64,
) -> NewEdge {
    NewEdge {
        src_key: src.to_owned(),
        dst_key: dst.to_owned(),
        relation,
        origin: Origin::Det,
        source: source.to_owned(),
        confidence: 1.0,
        evidence,
        valid_from,
        trust: crate::Trust::Structural,
        author: None,
        packet: None,
        extra: serde_json::json!({}),
    }
}

pub(crate) fn path_evidence(path: &str, start: Option<u32>, end: Option<u32>) -> Evidence {
    Evidence {
        path: Some(path.to_owned()),
        start,
        end,
        ..Evidence::default()
    }
}

/// At most `n` characters.
pub(crate) fn cap(text: &str, n: usize) -> String {
    match text.char_indices().nth(n) {
        Some((i, _)) => text[..i].to_owned(),
        None => text.to_owned(),
    }
}

/// The directory of a project-relative path, `.` for the root.
pub(crate) fn parent(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((dir, _)) if !dir.is_empty() => dir.to_owned(),
        _ => ".".to_owned(),
    }
}

pub(crate) fn join(dir: &str, name: &str) -> String {
    if dir == "." {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

fn dir_label(cfg: &ExtractConfig, dir: &str) -> String {
    if dir == "." {
        cfg.root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| ".".into())
    } else {
        dir.rsplit('/').next().unwrap_or(dir).to_owned()
    }
}

/// A project file as UTF-8 within `max_file_bytes`; `None` otherwise.
pub(crate) fn read_text(cfg: &ExtractConfig, rel: &str) -> Option<String> {
    let full = cfg.root.join(rel);
    let meta = std::fs::symlink_metadata(&full).ok()?;
    if !meta.is_file() || meta.len() > cfg.max_file_bytes {
        return None;
    }
    // T90-002: read through what was opened, never out of the project.
    let (_, bytes) = hae_config::opened::read_in(&cfg.root, &full).ok()?;
    (bytes.len() as u64 <= cfg.max_file_bytes)
        .then(|| String::from_utf8(bytes).ok())
        .flatten()
}

/// Lexically resolve `target` (with `/`, `.`, `..`) against the project-relative `dir`;
/// `None` when it leaves the root.
pub(crate) fn resolve_rel(dir: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = if target.starts_with('/') || dir == "." {
        Vec::new()
    } else {
        dir.split('/').collect()
    };
    for piece in target.split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}
