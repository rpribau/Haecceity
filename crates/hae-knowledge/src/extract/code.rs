//! Source files with tree-sitter (§3.1, §3.3): `Symbol`s with their line spans and signature
//! line, `File defines Symbol`, `calls`/`references` refs from the enclosing symbol (the store
//! resolves them, §3.1), and `imports` edges to project files and declared dependencies. Every
//! parse has a deadline (F13): a file that misses it is a `File` node only (`extra.timeout`).
//! The tree is walked with an explicit stack, so a deeply nested hostile file cannot overflow
//! the thread's stack.

use super::lang::{self, Act, At, Import};
use super::{Context, ExtractConfig, FileOut, Language, cap, elsewhere, join, parent, resolve_rel};
use crate::types::{NodeKind, Relation};
use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::time::{Duration, Instant};
use tree_sitter::{ParseOptions, ParseState, Parser, Tree};

/// The tree, or `None` when the deadline passed (or the grammar did not load).
pub(crate) fn parse(l: Language, src: &str, deadline: Duration) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(&lang::grammar(l)?).ok()?;
    let start = Instant::now();
    let mut progress = |_: &ParseState| {
        if start.elapsed() > deadline {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let mut read = |src: &str| {
        let bytes = src.as_bytes();
        parser.parse_with_options(
            &mut |i, _| if i < bytes.len() { &bytes[i..] } else { &[] },
            None,
            Some(ParseOptions::new().progress_callback(&mut progress)),
        )
    };
    let tree = read(src)?;
    if l == Language::Kotlin && tree.root_node().has_error() {
        let ended = lang::kotlin_ended(src);
        if let Some(t) = read(&ended).filter(|t| !t.root_node().has_error()) {
            return Some(t);
        }
    }
    Some(tree)
}

struct Scope {
    qual: String,
    /// The symbol refs inside are attributed to (`None` inside an `impl` but outside a method).
    key: Option<String>,
    class: bool,
}

pub(crate) fn extract(
    cfg: &ExtractConfig,
    ctx: &Context,
    l: Language,
    src: &str,
    deadline: Duration,
    out: &mut FileOut,
) {
    let defs = walk_tree(cfg, ctx, l, src, deadline, out);
    if !defs.is_empty() {
        link_declarations(cfg, ctx, &defs, out);
    }
}

/// Most headers a C/C++ file's definitions are linked into (each is parsed once per extraction).
const MAX_LINKED_HEADERS: usize = 16;

/// A C/C++ definition `sym:<file>::<qual>` gets a `references` edge to the declaration
/// `sym:<header>::<qual>` of each project header the file includes that declares the same
/// qualified name (`void Flame::burn() {}` in `flame.cpp` and `void burn();` in `class Flame` of
/// `flame.h`; a C function and its prototype).
fn link_declarations(
    cfg: &ExtractConfig,
    ctx: &Context,
    defs: &[(String, String, u32)],
    out: &mut FileOut,
) {
    let dir = parent(&out.path);
    let mut headers: Vec<String> = Vec::new();
    for spec in &out.includes {
        let found = super::include_candidates(&dir, spec)
            .into_iter()
            .find(|c| ctx.exists(cfg, c));
        if let Some(h) = found
            && h != out.path
            && !headers.contains(&h)
        {
            headers.push(h);
        }
    }
    for h in headers.into_iter().take(MAX_LINKED_HEADERS) {
        let keys = header_keys(cfg, ctx, &h);
        for (key, qual, line) in defs {
            let decl = format!("sym:{h}::{qual}");
            if keys.contains(&decl) {
                out.edge(key, &decl, Relation::References, "tree-sitter", Some(*line));
            }
        }
    }
}

/// The symbol keys a header yields, as its own extraction makes them (cached per walk).
fn header_keys(cfg: &ExtractConfig, ctx: &Context, header: &str) -> std::rc::Rc<HashSet<String>> {
    if let Some(k) = ctx.decls.borrow().get(header) {
        return k.clone();
    }
    let mut keys = HashSet::new();
    if let (Some(l), Some(text)) = (ctx.language(cfg, header), super::read_text(cfg, header))
        && matches!(l, Language::C | Language::Cpp)
    {
        let mut out = FileOut::new(cfg, header, 0);
        walk_tree(cfg, ctx, l, &text, super::PARSE_DEADLINE, &mut out);
        keys = out.symbol_keys();
    }
    let keys = std::rc::Rc::new(keys);
    ctx.decls
        .borrow_mut()
        .insert(header.to_owned(), keys.clone());
    keys
}

/// The walk of one file; returns its C/C++ function definitions as (key, qualified name, line).
fn walk_tree(
    cfg: &ExtractConfig,
    ctx: &Context,
    l: Language,
    src: &str,
    deadline: Duration,
    out: &mut FileOut,
) -> Vec<(String, String, u32)> {
    let mut defs = Vec::new();
    let Some(tree) = parse(l, src, deadline) else {
        out.timed_out();
        return defs;
    };
    let language = super::language_name(l);
    let file = out.file_key();
    let mut scopes: Vec<Scope> = Vec::new();
    let mut taken: HashMap<String, u32> = HashMap::new();
    let mut imports: Vec<(Import, u32)> = Vec::new();
    // Each node with its scope and its parent (`Node::parent` searches from the root every time).
    let mut stack = vec![(tree.root_node(), None::<usize>, None)];
    let mut cursor = tree.walk();
    while let Some((node, mut scope, parent)) = stack.pop() {
        // A `package a.b;` is no parent of what it names: it starts afresh and the file's other
        // top-level nodes, all that is on the stack, go under it.
        let names_the_file = lang::names_the_file(l, node);
        if names_the_file {
            scope = None;
        }
        let sc = scope.map(|i| &scopes[i]);
        let at = At {
            class: sc.is_some_and(|s| s.class),
            top: sc.is_none(),
            parent,
        };
        let line = node.start_position().row as u32 + 1;
        let mut inner = scope;
        match lang::classify(l, node, src, at) {
            Act::None => {}
            Act::Def {
                name,
                kind,
                class,
                prefix,
            } => {
                let qual = match (prefix, sc) {
                    (Some(p), Some(s)) if !s.qual.is_empty() => format!("{}::{p}::{name}", s.qual),
                    (Some(p), _) => format!("{p}::{name}"),
                    (None, Some(s)) if !s.qual.is_empty() => format!("{}::{name}", s.qual),
                    _ => name.clone(),
                };
                let base = format!("sym:{}::{qual}", out.path);
                let n = taken.entry(base.clone()).or_insert(0);
                *n += 1;
                let key = if *n == 1 { base } else { format!("{base}#{n}") };
                let end = node.end_position().row as u32 + 1;
                let signature = src[node.start_byte()..node.end_byte()]
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim();
                let made = out.node(
                    key.clone(),
                    NodeKind::Symbol,
                    &name,
                    &cap(signature, 200),
                    "tree-sitter",
                    Some((line, end)),
                    serde_json::json!({ "language": language, "symbol_kind": kind }),
                );
                if made {
                    out.edge(&file, &key, Relation::Defines, "tree-sitter", Some(line));
                    if matches!(l, Language::C | Language::Cpp)
                        && node.kind() == "function_definition"
                    {
                        defs.push((key.clone(), qual.clone(), line));
                    }
                }
                scopes.push(Scope {
                    qual,
                    key: made.then_some(key),
                    class,
                });
                inner = Some(scopes.len() - 1);
            }
            Act::Container(name) => {
                let qual = match sc {
                    Some(s) if !s.qual.is_empty() => format!("{}::{name}", s.qual),
                    _ => name,
                };
                scopes.push(Scope {
                    qual,
                    key: None,
                    class: true,
                });
                inner = Some(scopes.len() - 1);
            }
            Act::Call(name) => {
                if let Some(k) = sc.and_then(|s| s.key.clone()) {
                    out.reference(&k, &name, Relation::Calls, line);
                }
            }
            Act::MacroCalls(calls) => {
                if let Some(k) = sc.and_then(|s| s.key.clone()) {
                    for (name, offset) in calls {
                        out.reference(&k, &name, Relation::Calls, line + offset);
                    }
                }
            }
            Act::TypeRef(name) => {
                if let Some(k) = sc.and_then(|s| s.key.clone())
                    && lang::identifier(&name)
                {
                    out.reference(&k, &name, Relation::References, line);
                }
            }
            Act::Import(list) => {
                for i in &list {
                    if let Import::Include(spec) = i {
                        out.includes.push(spec.clone());
                    }
                }
                imports.extend(list.into_iter().map(|i| (i, line)));
            }
        }
        if names_the_file {
            stack.iter_mut().for_each(|(_, s, _)| *s = inner);
        }
        let children: Vec<_> = node.named_children(&mut cursor).collect();
        stack.extend(children.into_iter().rev().map(|c| (c, inner, Some(node))));
    }
    for (import, line) in imports {
        if let Some(dst) = resolve_import(cfg, ctx, &out.path, &import) {
            out.edge(&file, &dst, Relation::Imports, "tree-sitter", Some(line));
        } else if let Import::Py {
            module,
            level: 0,
            names,
        } = &import
        {
            // Neither the project's nor declared: maybe another project's (T97-002).
            if names.is_empty() {
                out.reference(
                    &file,
                    &elsewhere::import(module, "*"),
                    Relation::Imports,
                    line,
                );
            }
            for name in names {
                out.reference(
                    &file,
                    &elsewhere::import(module, name),
                    Relation::Imports,
                    line,
                );
            }
        }
    }
    defs
}

/// `dir` and every folder above it, nearest first, the root (`.`) last.
fn ancestors(dir: &str) -> Vec<String> {
    let mut out = vec![dir.to_owned()];
    while out.last().is_some_and(|d| d != ".") {
        out.push(parent(&out[out.len() - 1]));
    }
    out
}

/// The key an import points at: a project `File` or a declared `Dependency`; `None` otherwise.
fn resolve_import(
    cfg: &ExtractConfig,
    ctx: &Context,
    path: &str,
    import: &Import,
) -> Option<String> {
    let dir = parent(path);
    let file = |rel: &str| ctx.exists(cfg, rel).then(|| format!("file:{rel}"));
    let first_of = |candidates: Vec<String>| candidates.iter().find_map(|c| file(c));
    match import {
        Import::RustUse(text) => {
            let first = text
                .trim_start_matches("::")
                .split([':', '{', ' ', ';', ','])
                .next()?;
            if matches!(first, "crate" | "self" | "super" | "") {
                return None;
            }
            ctx.deps_of(path, "cargo")
                .into_iter()
                .find(|d| d.name.replace('-', "_") == first)
                .map(|d| d.key())
        }
        Import::RustMod(name) => {
            let stem = path.rsplit('/').next()?.trim_end_matches(".rs");
            let base = if matches!(stem, "mod" | "lib" | "main") {
                dir
            } else {
                join(&dir, stem)
            };
            first_of(vec![
                join(&base, &format!("{name}.rs")),
                join(&base, &format!("{name}/mod.rs")),
            ])
        }
        Import::Js(spec) => {
            if spec.starts_with('.') {
                let base = resolve_rel(&dir, spec)?;
                let mut candidates = vec![base.clone()];
                let exts = ["ts", "tsx", "js", "jsx", "mjs", "cjs", "mts", "cts", "d.ts"];
                candidates.extend(exts.iter().map(|e| format!("{base}.{e}")));
                candidates.extend(exts.iter().map(|e| format!("{base}/index.{e}")));
                if let Some(stem) = base.strip_suffix(".js") {
                    candidates.extend(["ts", "tsx"].iter().map(|e| format!("{stem}.{e}")));
                }
                first_of(candidates)
            } else {
                let spec = spec.strip_prefix("npm:").unwrap_or(spec);
                let mut parts = spec.split('/');
                let first = parts.next()?;
                let name = if first.starts_with('@') {
                    format!("{first}/{}", parts.next()?)
                } else {
                    first.to_owned()
                };
                ctx.deps_of(path, "npm")
                    .into_iter()
                    .find(|d| d.name == name)
                    .map(|d| d.key())
            }
        }
        Import::Py { module, level, .. } => {
            let rel_module = module.replace('.', "/");
            let candidates = |root: &str| {
                let base = if rel_module.is_empty() {
                    root.to_owned()
                } else {
                    join(root, &rel_module)
                };
                vec![format!("{base}.py"), join(&base, "__init__.py")]
            };
            if *level > 0 {
                let mut root = dir;
                for _ in 1..*level {
                    if root == "." {
                        return None;
                    }
                    root = parent(&root);
                }
                return first_of(candidates(&root));
            }
            let pkg = ctx.package_of(path).map(|m| m.dir.clone());
            let mut roots: Vec<String> = Vec::new();
            if let Some(p) = &pkg {
                roots.push(p.clone());
                roots.push(join(p, "src"));
            }
            roots.push(dir);
            roots.push(".".into());
            if let Some(found) = roots.iter().find_map(|r| first_of(candidates(r))) {
                return Some(found);
            }
            let norm = |s: &str| s.to_lowercase().replace(['-', '.'], "_");
            let first = norm(module.split('.').next()?);
            ctx.deps_of(path, "pypi")
                .into_iter()
                .find(|d| norm(&d.name) == first)
                .map(|d| d.key())
        }
        Import::Go(p) => ctx
            .deps_of(path, "go")
            .into_iter()
            .find(|d| p == &d.name || p.starts_with(&format!("{}/", d.name)))
            .map(|d| d.key()),
        Import::Bash(arg) => {
            if arg.contains('$') {
                return None;
            }
            file(&resolve_rel(&dir, arg)?)
        }
        Import::Swift(module) => {
            // A target of the same `Package.swift`, then a product a `.product(name:package:)`
            // names, then a dependency named like the module.
            let own = ctx.package_of(path).filter(|m| m.ecosystem == "swift");
            if let Some(own) = own {
                let target = (ctx.manifests.values()).find(|t| {
                    t.path == own.path
                        && t.dir != parent(&t.path)
                        && t.package.as_ref().is_some_and(|p| &p.0 == module)
                });
                if let Some(t) = target {
                    return (t.dir != own.dir).then(|| t.key());
                }
            }
            let deps = ctx.deps_of(path, "swift");
            let root = own.and_then(|o| ctx.manifests.get(&parent(&o.path)));
            let product = root.and_then(|r| r.products.iter().find(|(p, _)| p == module));
            if let Some((_, package)) = product
                && let Some(d) = deps.iter().find(|d| d.name.eq_ignore_ascii_case(package))
            {
                return Some(d.key());
            }
            let norm = |s: &str| s.to_lowercase().replace(['-', '_', '.'], "");
            let m = norm(module);
            deps.into_iter()
                .find(|d| norm(&d.name) == m || norm(&d.name) == format!("swift{m}"))
                .map(|d| d.key())
        }
        Import::Include(spec) => {
            // Only a project file: `<stdio.h>` and other system headers are not in the walk.
            let found = super::include_candidates(&dir, spec)
                .into_iter()
                .find(|c| ctx.exists(cfg, c))?;
            (found != path).then(|| format!("file:{found}"))
        }
        Import::Jvm(name) => {
            // `a.b.C`, `a.b.C.Inner` and `a.b.C.member` are the file `a/b/C`: packages and members
            // start in lower case, types do not. `a.b.*` names no file.
            let parts: Vec<&str> = name.split('.').collect();
            let at = (parts.iter()).position(|p| !p.starts_with(|c: char| c.is_lowercase()))?;
            let found = ctx.jvm_file(cfg, path, &parts[..=at])?;
            (found != path).then(|| format!("file:{found}"))
        }
        Import::Ruby { path: p, relative } => {
            let p = format!("{}.rb", p.strip_suffix(".rb").unwrap_or(p));
            if *relative {
                return file(&resolve_rel(&dir, &p)?);
            }
            // `require "hearth/flame"`: under the nearest `lib/`; the rest are gems. `./x` is
            // relative to where the program was started.
            if p.starts_with('.') {
                return None;
            }
            first_of(
                (ancestors(&dir).iter())
                    .filter_map(|d| resolve_rel(&join(d, "lib"), &format!("./{p}")))
                    .collect(),
            )
        }
        Import::PhpUse(name) => {
            // The PSR-4 folders of the `composer.json` files above, the longest prefix first, then
            // the namespace as folders.
            let mut candidates: Vec<(usize, String)> = Vec::new();
            for d in ancestors(&dir) {
                if let Some(m) = (ctx.manifests.get(&d)).filter(|m| m.ecosystem == "composer") {
                    for (prefix, folder) in &m.products {
                        if let Some(rest) = name.strip_prefix(prefix.as_str()) {
                            let rel = format!("./{folder}/{}.php", rest.replace('\\', "/"));
                            candidates.extend(resolve_rel(&d, &rel).map(|c| (prefix.len(), c)));
                        }
                    }
                }
                let rel = format!("./{}.php", name.replace('\\', "/"));
                candidates.extend(resolve_rel(&d, &rel).map(|c| (0, c)));
            }
            candidates.sort_by_key(|(len, _)| std::cmp::Reverse(*len));
            first_of(candidates.into_iter().map(|(_, c)| c).collect())
        }
        // `./x` and `__DIR__ . '/x'` are beside the file; `x` may start at any folder above it too.
        Import::PhpFile(p) if p.starts_with('.') => file(&resolve_rel(&dir, p)?),
        Import::PhpFile(p) => first_of(
            (ancestors(&dir).iter())
                .filter_map(|d| resolve_rel(d, p))
                .collect(),
        ),
        Import::CSharp(name) => {
            // The project (`.csproj`) whose root namespace is the namespace or holds it, then a
            // NuGet package of the file's own projects named so (`Newtonsoft.Json`).
            let lower = name.to_lowercase();
            let under = |ns: &str| {
                let ns = ns.to_lowercase();
                lower == ns || lower.starts_with(&format!("{ns}."))
            };
            let own = ctx.package_of(path).map(|m| m.key());
            let project = (ctx.manifests.values())
                .filter(|m| m.ecosystem == "nuget" && m.package.is_some())
                .filter(|m| m.go_module.as_deref().is_some_and(under))
                .max_by_key(|m| m.go_module.as_ref().map_or(0, String::len));
            if let Some(p) = project {
                return (Some(p.key()) != own).then(|| p.key());
            }
            ctx.deps_of(path, "nuget")
                .into_iter()
                .filter(|d| under(&d.name))
                .max_by_key(|d| d.name.len())
                .map(|d| d.key())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadline_cuts_a_long_parse() {
        let src: String = (0..20_000)
            .map(|i| format!("fn f{i}() {{ g{i}(1, 2, 3); }}\n"))
            .collect();
        assert!(parse(Language::Rust, &src, Duration::ZERO).is_none());
        assert!(parse(Language::Rust, &src, Duration::from_secs(30)).is_some());
    }

    /// A file that misses the deadline is a `File` node only, marked `timeout` (F13).
    #[test]
    fn a_timed_out_file_is_a_file_node_only() {
        let cfg = ExtractConfig {
            root: std::env::temp_dir(),
            languages: vec![Language::Rust],
            exclude: Vec::new(),
            max_files: 10,
            max_file_bytes: 1 << 20,
            git: false,
            secrets: Vec::new(),
        };
        let ctx = Context::new(Default::default(), Some(Default::default()));
        let src: String = (0..20_000).map(|i| format!("fn f{i}() {{}}\n")).collect();
        let mut out = FileOut::new(&cfg, "big.rs", 0);
        extract(&cfg, &ctx, Language::Rust, &src, Duration::ZERO, &mut out);
        let mut batch = crate::types::Batch::default();
        out.finish(Some(Language::Rust), &mut batch);
        assert_eq!(batch.nodes.len(), 1);
        assert_eq!(batch.nodes[0].key, "file:big.rs");
        assert_eq!(batch.nodes[0].extra["timeout"], true);
        assert!(batch.refs.is_empty());
    }

    /// Calls inside Rust macro arguments are calls of the enclosing symbol, on their own line;
    /// a macro whose arguments are not expressions gives none, and nesting is bounded.
    #[test]
    fn calls_inside_rust_macros() {
        let cfg = ExtractConfig {
            root: std::env::temp_dir(),
            languages: vec![Language::Rust],
            exclude: Vec::new(),
            max_files: 10,
            max_file_bytes: 1 << 20,
            git: false,
            secrets: Vec::new(),
        };
        let ctx = Context::new(Default::default(), Some(Default::default()));
        let src = r#"fn main() {
    println!("{}", open(1));
    let v = vec![parse(2); 3];
    assert_eq!(
        format!("{:?}", store.load()),
        dbg!(Thing::new(überall()))
    );
    my_dsl!(a => b, c ~ d(e));
}
"#;
        let mut out = FileOut::new(&cfg, "src/main.rs", 0);
        extract(
            &cfg,
            &ctx,
            Language::Rust,
            src,
            Duration::from_secs(30),
            &mut out,
        );
        let mut batch = crate::types::Batch::default();
        out.finish(Some(Language::Rust), &mut batch);
        let mut calls: Vec<(String, u32)> = (batch.refs.iter())
            .filter(|r| r.relation == Relation::Calls)
            .map(|r| (r.name.clone(), r.start))
            .collect();
        calls.sort();
        assert_eq!(
            calls,
            [
                ("load".to_owned(), 5),
                ("new".to_owned(), 6),
                ("open".to_owned(), 2),
                ("parse".to_owned(), 3),
                ("überall".to_owned(), 6),
            ]
        );
        // Deeply nested macros: bounded, no overflow, the outer levels still read.
        let deep = format!(
            "fn g() {{ {}h(){} }}\n",
            "m!(".repeat(5_000),
            ")".repeat(5_000)
        );
        let mut out = FileOut::new(&cfg, "src/deep.rs", 0);
        extract(
            &cfg,
            &ctx,
            Language::Rust,
            &deep,
            Duration::from_secs(30),
            &mut out,
        );
    }
}
