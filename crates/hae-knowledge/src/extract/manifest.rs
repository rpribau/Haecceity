//! Package manifests (§2.1 `Package`, `Dependency`): `Cargo.toml` with `[package]`,
//! `package.json`, `pyproject.toml` (`[project]` or `[tool.poetry]`), `go.mod`, `Package.swift`,
//! `composer.json`, and the build files of `buildfiles.rs` (C, C++, C#, Java, Kotlin, Ruby).
//! A manifest that does not define a package (a Cargo workspace root) still declares
//! dependencies.

use crate::types::Relation;
use toml_edit::{DocumentMut, Item, TableLike};

pub(crate) const NAMES: [&str; 6] = [
    "Cargo.toml",
    "Package.swift",
    "composer.json",
    "go.mod",
    "package.json",
    "pyproject.toml",
];

/// One of [`NAMES`], or a build file (`buildfiles.rs`).
pub(crate) fn is_manifest(path: &str) -> bool {
    NAMES.contains(&path.rsplit('/').next().unwrap_or(path))
        || super::buildfiles::is_build_file(path)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Dep {
    pub ecosystem: &'static str,
    pub name: String,
    pub version: String,
}

impl Dep {
    pub(crate) fn key(&self) -> String {
        format!("dep:{}:{}", self.ecosystem, self.name)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Manifest {
    /// The manifest file (the evidence of the `Package` node and its edges).
    pub path: String,
    pub dir: String,
    pub mtime: u64,
    pub ecosystem: &'static str,
    /// `(name, description)` when the manifest defines a package.
    pub package: Option<(String, String)>,
    pub deps: Vec<Dep>,
    /// `go.mod`'s module path (imports under it are the project's own), or a `.csproj`'s root
    /// namespace (a `using` under it points at that project).
    pub go_module: Option<String>,
    /// `Package.swift`'s targets, each a package of its own (same `path`, the target's `dir`).
    pub targets: Vec<Manifest>,
    /// Edges from this package to other packages: the root `contains` its Swift targets, a
    /// target `imports` the targets it depends on.
    pub links: Vec<(Relation, String)>,
    /// SwiftPM product name → the dependency name that provides it (`.product(name:package:)`), or
    /// a `composer.json`'s PSR-4 namespace prefix → its folder.
    pub products: Vec<(String, String)>,
}

impl Manifest {
    pub(crate) fn key(&self) -> String {
        format!("pkg:{}", self.dir)
    }

    /// Two manifests in one directory are one package: the smaller path names it, deps add up.
    pub(crate) fn merge(&mut self, mut other: Manifest) {
        if other.path < self.path {
            std::mem::swap(self, &mut other);
        }
        // A `Gemfile` or `build.gradle` names no package; the `*.gemspec` or `settings.gradle` does.
        let unnamed = |p: &(String, String)| p.0.is_empty() && self.ecosystem == other.ecosystem;
        if self.package.as_ref().is_none_or(unnamed) {
            self.package = other.package.or(self.package.take());
        }
        self.go_module = self.go_module.take().or(other.go_module);
        self.targets.extend(other.targets);
        self.links.extend(other.links);
        self.products.extend(other.products);
        for d in other.deps {
            if !self.deps.contains(&d) {
                self.deps.push(d);
            }
        }
    }
}

pub(crate) fn parse(path: &str, text: &str, mtime: u64) -> Manifest {
    let dir = super::parent(path);
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut m = Manifest {
        path: path.to_owned(),
        dir,
        mtime,
        ecosystem: "",
        package: None,
        deps: Vec::new(),
        go_module: None,
        targets: Vec::new(),
        links: Vec::new(),
        products: Vec::new(),
    };
    match name {
        "Cargo.toml" => cargo(text, &mut m),
        "package.json" => npm(text, &mut m),
        "composer.json" => composer(text, &mut m),
        "pyproject.toml" => python(text, &mut m),
        "go.mod" => go(text, &mut m),
        "Package.swift" => super::swiftpm::parse(text, &mut m),
        _ if super::buildfiles::is_build_file(path) => super::buildfiles::parse(name, text, &mut m),
        _ => {}
    }
    m
}

fn str_of(item: Option<&Item>) -> String {
    item.and_then(Item::as_str).unwrap_or_default().to_owned()
}

fn table<'a>(doc: &'a DocumentMut, path: &[&str]) -> Option<&'a dyn TableLike> {
    let mut item: &Item = doc.as_item();
    for p in path {
        item = item.get(p)?;
    }
    item.as_table_like()
}

fn cargo(text: &str, m: &mut Manifest) {
    m.ecosystem = "cargo";
    let Ok(doc) = text.parse::<DocumentMut>() else {
        return;
    };
    if let Some(pkg) = table(&doc, &["package"]) {
        m.package = Some((str_of(pkg.get("name")), str_of(pkg.get("description"))));
    }
    let mut tables: Vec<&dyn TableLike> = Vec::new();
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        tables.extend(table(&doc, &[section]));
        tables.extend(table(&doc, &["workspace", section]));
    }
    if let Some(targets) = table(&doc, &["target"]) {
        for (_, t) in targets.iter() {
            for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
                tables.extend(t.get(section).and_then(Item::as_table_like));
            }
        }
    }
    for t in tables {
        for (name, spec) in t.iter() {
            let version = if let Some(v) = spec.as_str() {
                v.to_owned()
            } else if let Some(t) = spec.as_table_like() {
                if t.get("workspace").and_then(Item::as_bool) == Some(true) {
                    "workspace".to_owned()
                } else if t.get("path").is_some() {
                    format!("path {}", str_of(t.get("path")))
                } else {
                    str_of(t.get("version"))
                }
            } else {
                String::new()
            };
            push(m, "cargo", name, &version);
        }
    }
}

fn npm(text: &str, m: &mut Manifest) {
    m.ecosystem = "npm";
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return;
    };
    let s = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .to_owned()
    };
    m.package = Some((s("name"), s("description")));
    for section in [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ] {
        if let Some(deps) = v.get(section).and_then(|d| d.as_object()) {
            for (name, version) in deps {
                push(m, "npm", name, version.as_str().unwrap_or_default());
            }
        }
    }
}

/// Most PSR-4 folders one `composer.json` gives (each `use` looks in all of them).
const MAX_PSR4: usize = 200;

/// `name`, `description` and the PSR-4 folders. Its `require` list is not read.
fn composer(text: &str, m: &mut Manifest) {
    m.ecosystem = "composer";
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return;
    };
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    m.package = Some((s("name"), s("description")));
    for section in ["autoload", "autoload-dev"] {
        for (prefix, folders) in v[section]["psr-4"].as_object().into_iter().flatten() {
            let list = folders
                .as_array()
                .map_or(std::slice::from_ref(folders), Vec::as_slice);
            for f in list.iter().filter_map(|f| f.as_str()) {
                if m.products.len() < MAX_PSR4 {
                    m.products.push((prefix.clone(), f.to_owned()));
                }
            }
        }
    }
}

fn python(text: &str, m: &mut Manifest) {
    m.ecosystem = "pypi";
    let Ok(doc) = text.parse::<DocumentMut>() else {
        return;
    };
    if let Some(p) = table(&doc, &["project"]) {
        m.package = Some((str_of(p.get("name")), str_of(p.get("description"))));
        if let Some(deps) = p.get("dependencies").and_then(Item::as_array) {
            for d in deps.iter().filter_map(|d| d.as_str()) {
                let name: String = d
                    .trim()
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                    .collect();
                let version = d.trim()[name.len()..].trim();
                push(m, "pypi", &name, version);
            }
        }
    }
    if let Some(p) = table(&doc, &["tool", "poetry"]) {
        if m.package.is_none() {
            m.package = Some((str_of(p.get("name")), str_of(p.get("description"))));
        }
        if let Some(deps) = p.get("dependencies").and_then(Item::as_table_like) {
            for (name, spec) in deps.iter().filter(|(n, _)| *n != "python") {
                push(m, "pypi", name, spec.as_str().unwrap_or_default());
            }
        }
    }
}

fn go(text: &str, m: &mut Manifest) {
    m.ecosystem = "go";
    let mut in_require = false;
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or("").trim();
        if let Some(module) = line.strip_prefix("module ") {
            let module = module.trim().trim_matches('"').to_owned();
            let name = module.rsplit('/').next().unwrap_or(&module).to_owned();
            m.package = Some((name, String::new()));
            m.go_module = Some(module);
        } else if line == "require (" {
            in_require = true;
        } else if in_require && line == ")" {
            in_require = false;
        } else {
            let spec = if in_require {
                Some(line)
            } else {
                line.strip_prefix("require ")
            };
            if let Some(spec) = spec {
                let mut parts = spec.split_whitespace();
                if let (Some(name), Some(version)) = (parts.next(), parts.next()) {
                    push(m, "go", name, version);
                }
            }
        }
    }
}

fn push(m: &mut Manifest, ecosystem: &'static str, name: &str, version: &str) {
    if name.is_empty() || m.deps.iter().any(|d| d.name == name) {
        return;
    }
    m.deps.push(Dep {
        ecosystem,
        name: name.to_owned(),
        version: version.to_owned(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_package_and_dependencies() {
        let m = parse(
            "crates/a/Cargo.toml",
            "[package]\nname = \"a\"\ndescription = \"the a\"\n[dependencies]\nserde = \"1\"\n\
             tokio = { version = \"1.4\", features = [\"rt\"] }\nlocal = { path = \"../b\" }\n\
             [dev-dependencies]\nserde_json.workspace = true\n",
            7,
        );
        assert_eq!(m.key(), "pkg:crates/a");
        assert_eq!(m.package, Some(("a".into(), "the a".into())));
        let deps: Vec<(String, String)> = m
            .deps
            .iter()
            .map(|d| (d.key(), d.version.clone()))
            .collect();
        assert_eq!(
            deps,
            [
                ("dep:cargo:serde".into(), "1".into()),
                ("dep:cargo:tokio".into(), "1.4".into()),
                ("dep:cargo:local".into(), "path ../b".into()),
                ("dep:cargo:serde_json".into(), "workspace".into()),
            ]
        );
    }

    #[test]
    fn workspace_root_is_no_package() {
        let m = parse(
            "Cargo.toml",
            "[workspace]\n[workspace.dependencies]\nserde = \"1.0\"\n",
            0,
        );
        assert_eq!(m.dir, ".");
        assert!(m.package.is_none());
        assert_eq!(m.deps[0].key(), "dep:cargo:serde");
    }

    #[test]
    fn python_go_and_broken_manifests() {
        let p = parse(
            "py/pyproject.toml",
            "[project]\nname = \"tool\"\ndependencies = [\"requests>=2\", \"rich\"]\n",
            0,
        );
        assert_eq!(p.package.as_ref().unwrap().0, "tool");
        assert_eq!(p.deps[0].name, "requests");
        assert_eq!(p.deps[0].version, ">=2");
        let g = parse(
            "go.mod",
            "module example.com/srv\n\nrequire (\n\tgithub.com/x/y v1.2.0 // indirect\n)\nrequire golang.org/z v0.1.0\n",
            0,
        );
        assert_eq!(g.package.as_ref().unwrap().0, "srv");
        assert_eq!(g.go_module.as_deref(), Some("example.com/srv"));
        assert_eq!(g.deps.len(), 2);
        assert!(parse("Cargo.toml", "[[[ not toml", 0).package.is_none());
        assert!(parse("package.json", "{ not json", 0).package.is_none());
    }

    /// `Package.swift`: literal strings only; the other dependency forms, target dependency
    /// forms, a target path that leaves the package, a computed name.
    #[test]
    fn swift_package_forms() {
        let m = parse(
            "app/Package.swift",
            r#"
import PackageDescription
let name = "Computed"
let package = Package(
    name: name,
    dependencies: [
        .package(name: "Glow", url: "git@example.invalid:o/glow-kit.git", .exact("1.0.0")),
        .package(path: "../Ember"),
        .package(id: "scope.ash", from: "0.1.0"),
    ],
    targets: [
        .target(name: "A", dependencies: [.target(name: "B"), .byName(name: "Ember"), "Glow"]),
        .target(name: "B", path: "src/b"),
        .target(name: "Out", path: "../../outside"),
        .testTarget(name: "ATests", dependencies: ["A"]),
        .plugin(name: "Gen", capability: .buildTool()),
        .target(name: "\(name)X"),
    ]
)
"#,
            0,
        );
        assert_eq!(m.ecosystem, "swift");
        assert_eq!(m.package, Some((String::new(), String::new())));
        let deps: Vec<(String, String)> = (m.deps.iter())
            .map(|d| (d.key(), d.version.clone()))
            .collect();
        assert_eq!(
            deps,
            [
                ("dep:swift:Glow".into(), ".exact(\"1.0.0\")".into()),
                ("dep:swift:Ember".into(), "path ../Ember".into()),
                ("dep:swift:scope.ash".into(), String::new()),
            ]
        );
        let targets: Vec<(String, String)> = (m.targets.iter())
            .map(|t| (t.key(), t.package.clone().unwrap().0))
            .collect();
        assert_eq!(
            targets,
            [
                ("pkg:app/Sources/A".into(), "A".into()),
                ("pkg:app/src/b".into(), "B".into()),
                ("pkg:app/Tests/ATests".into(), "ATests".into()),
                ("pkg:app/Plugins/Gen".into(), "Gen".into()),
            ]
        );
        let a = &m.targets[0];
        assert_eq!(a.links, [(Relation::Imports, "pkg:app/src/b".to_owned())]);
        let a_deps: Vec<&str> = a.deps.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(a_deps, ["Ember", "Glow"]);
        assert_eq!(
            m.targets[2].links,
            [(Relation::Imports, "pkg:app/Sources/A".to_owned())]
        );
        assert_eq!(m.links.len(), 4);
        assert!(
            parse("Package.swift", "let package = Package(", 0)
                .deps
                .is_empty()
        );
    }
}
