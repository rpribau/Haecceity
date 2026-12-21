//! `Package.swift` (SwiftPM) as a manifest. It is Swift code, not data: it is parsed with the
//! Swift grammar and only literal strings are taken from the `Package(…)` call; anything
//! computed (a variable, an interpolation, a function) is skipped, never run. The package's
//! name and its `.package(…)` dependencies go on the root `Manifest`; each target becomes a
//! `Manifest` of its own at its directory (`path:`, or SwiftPM's default `Sources/<name>`,
//! `Tests/<name>` for a test target, `Plugins/<name>` for a plugin).

use super::manifest::{Dep, Manifest};
use super::{Language, PARSE_DEADLINE, code, resolve_rel};
use crate::types::Relation;
use tree_sitter::Node;

const TARGETS: [&str; 7] = [
    "target",
    "executableTarget",
    "testTarget",
    "macro",
    "plugin",
    "systemLibrary",
    "binaryTarget",
];

pub(crate) fn parse(text: &str, m: &mut Manifest) {
    m.ecosystem = "swift";
    let Some(tree) = code::parse(Language::Swift, text, PARSE_DEADLINE) else {
        return;
    };
    // The first `Package(…)` call, found with an explicit stack (a hostile file is deep).
    let mut stack = vec![tree.root_node()];
    let mut cursor = tree.walk();
    let call = loop {
        let Some(node) = stack.pop() else { return };
        if node.kind() == "call_expression"
            && node
                .named_child(0)
                .is_some_and(|f| f.kind() == "simple_identifier" && txt(f, text) == "Package")
        {
            break node;
        }
        let children: Vec<_> = node.named_children(&mut cursor).collect();
        stack.extend(children.into_iter().rev());
    };
    let root = args(call, text);
    let get = |label: &str| root.iter().find(|(l, _)| l == label).map(|(_, v)| *v);
    let name = get("name").and_then(|v| lit(v, text)).unwrap_or_default();
    m.package = Some((name, String::new()));
    for d in get("dependencies").map_or(Vec::new(), |a| elements(a)) {
        if let Some(dep) = package_dep(d, text)
            && !m.deps.iter().any(|x| x.name == dep.name)
        {
            m.deps.push(dep);
        }
    }
    // (target manifest, the names it depends on by string, `.target(name:)` or `.byName`)
    let mut targets: Vec<(Manifest, Vec<String>)> = Vec::new();
    for t in get("targets").map_or(Vec::new(), |a| elements(a)) {
        let Some(kind) = member(t, text).filter(|k| TARGETS.contains(k)) else {
            continue;
        };
        let targs = args(t, text);
        let tget = |label: &str| targs.iter().find(|(l, _)| l == label).map(|(_, v)| *v);
        let Some(tname) = tget("name").and_then(|v| lit(v, text)) else {
            continue;
        };
        let path = match tget("path") {
            Some(p) => match lit(p, text) {
                Some(p) => p,
                None => continue,
            },
            None if kind == "testTarget" => format!("Tests/{tname}"),
            None if kind == "plugin" => format!("Plugins/{tname}"),
            None => format!("Sources/{tname}"),
        };
        let Some(dir) = resolve_rel(&m.dir, &path) else {
            continue;
        };
        if dir == m.dir || targets.iter().any(|(t, _)| t.dir == dir) {
            continue;
        }
        let mut target = Manifest {
            path: m.path.clone(),
            dir,
            mtime: m.mtime,
            ecosystem: "swift",
            package: Some((tname, format!("SwiftPM .{kind}"))),
            deps: Vec::new(),
            go_module: None,
            targets: Vec::new(),
            links: Vec::new(),
            products: Vec::new(),
        };
        let mut names = Vec::new();
        for d in tget("dependencies").map_or(Vec::new(), |a| elements(a)) {
            if let Some(s) = lit(d, text) {
                names.push(s);
                continue;
            }
            let dargs = args(d, text);
            let dget = |label: &str| {
                (dargs.iter().find(|(l, _)| l == label)).and_then(|(_, v)| lit(*v, text))
            };
            match member(d, text) {
                Some("target" | "byName") => names.extend(dget("name")),
                Some("product") => {
                    if let (Some(product), Some(package)) = (dget("name"), dget("package")) {
                        add_dep(&m.deps, &package, &mut target.deps);
                        m.products.push((product, package));
                    }
                }
                _ => {}
            }
        }
        targets.push((target, names));
    }
    let all: Vec<(String, String)> = (targets.iter())
        .map(|(t, _)| (name_of(t), t.key()))
        .collect();
    for (mut target, names) in targets {
        for n in names {
            match all.iter().find(|(tn, _)| *tn == n) {
                Some((_, key)) => target.links.push((Relation::Imports, key.clone())),
                // A bare name that is not a target is a product named like its package.
                None => add_dep(&m.deps, &n, &mut target.deps),
            }
        }
        m.links.push((Relation::Contains, target.key()));
        m.targets.push(target);
    }
}

fn name_of(m: &Manifest) -> String {
    m.package.as_ref().map(|p| p.0.clone()).unwrap_or_default()
}

/// The root dependency named `name` (SwiftPM identities ignore case), once.
fn add_dep(root: &[Dep], name: &str, out: &mut Vec<Dep>) {
    let found = root.iter().find(|d| d.name.eq_ignore_ascii_case(name));
    if let Some(d) = found
        && !out.contains(d)
    {
        out.push(d.clone());
    }
}

/// `.package(url: "…/name.git", from: "1.0")`, `.package(path: "../x")`,
/// `.package(id: "scope.name", …)`; `name:` (older manifests) names it. The version is the
/// literal text of the other arguments.
fn package_dep(node: Node, src: &str) -> Option<Dep> {
    if member(node, src) != Some("package") {
        return None;
    }
    let args = args(node, src);
    let get = |label: &str| (args.iter().find(|(l, _)| l == label)).and_then(|(_, v)| lit(*v, src));
    let last = |s: &str| {
        let s = s.trim_end_matches('/');
        let s = s.rsplit(['/', ':']).next().unwrap_or(s);
        s.strip_suffix(".git").unwrap_or(s).to_owned()
    };
    let (name, version) = if let Some(url) = get("url") {
        let version = (args.iter())
            .filter(|(l, _)| !matches!(l.as_str(), "url" | "name"))
            .map(|(l, v)| match l.as_str() {
                "" => txt(*v, src).to_owned(),
                l => format!("{l}: {}", txt(*v, src)),
            })
            .collect::<Vec<_>>()
            .join(", ");
        (get("name").unwrap_or_else(|| last(&url)), version)
    } else if let Some(path) = get("path") {
        (
            get("name").unwrap_or_else(|| last(&path)),
            format!("path {path}"),
        )
    } else {
        (get("id")?, String::new())
    };
    (!name.is_empty()).then_some(Dep {
        ecosystem: "swift",
        name,
        version,
    })
}

fn txt<'s>(node: Node, src: &'s str) -> &'s str {
    node.utf8_text(src.as_bytes()).unwrap_or("")
}

/// A plain string literal's text; `None` for anything else (interpolation, escapes, raw or
/// multi-line strings, expressions): computed values are skipped.
fn lit(node: Node, src: &str) -> Option<String> {
    if node.kind() != "line_string_literal" {
        return None;
    }
    let mut cursor = node.walk();
    let mut out = String::new();
    for c in node.named_children(&mut cursor) {
        if c.kind() != "line_str_text" {
            return None;
        }
        out.push_str(txt(c, src));
    }
    Some(out)
}

/// `.name(…)`: the member a leading-dot call names.
fn member<'s>(call: Node, src: &'s str) -> Option<&'s str> {
    if call.kind() != "call_expression" {
        return None;
    }
    let f = call
        .named_child(0)
        .filter(|f| f.kind() == "prefix_expression")?;
    f.child_by_field_name("target").map(|t| txt(t, src))
}

/// A call's arguments as `(label, value)`; an unlabelled argument has the label `""`.
fn args<'t>(call: Node<'t>, src: &str) -> Vec<(String, Node<'t>)> {
    let mut cursor = call.walk();
    let Some(suffix) = (call.named_children(&mut cursor)).find(|c| c.kind() == "call_suffix")
    else {
        return Vec::new();
    };
    let mut cursor = suffix.walk();
    let Some(list) = (suffix.named_children(&mut cursor)).find(|c| c.kind() == "value_arguments")
    else {
        return Vec::new();
    };
    let mut cursor = list.walk();
    (list.named_children(&mut cursor))
        .filter(|a| a.kind() == "value_argument")
        .filter_map(|a| {
            let label = a.child_by_field_name("name").map_or("", |l| txt(l, src));
            Some((label.to_owned(), a.child_by_field_name("value")?))
        })
        .collect()
}

/// An array literal's elements; nothing for any other value.
fn elements(node: Node) -> Vec<Node> {
    if node.kind() != "array_literal" {
        return Vec::new();
    }
    let mut cursor = node.walk();
    node.children_by_field_name("element", &mut cursor)
        .collect()
}
