//! Source files with tree-sitter (§3.1, §3.3): `Symbol`s with their line spans and signature
//! line, `File defines Symbol`, `calls`/`references` refs from the enclosing symbol (the store
//! resolves them, §3.1), and `imports` edges to project files and declared dependencies. Every
//! parse has a deadline (F13): a file that misses it is a `File` node only (`extra.timeout`).
//! The tree is walked with an explicit stack, so a deeply nested hostile file cannot overflow
//! the thread's stack.

use super::lang::{self, Act, At, Import};
use super::{Context, ExtractConfig, FileOut, Language, cap, join, parent, resolve_rel};
use crate::types::{NodeKind, Relation};
use std::collections::HashMap;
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
    let bytes = src.as_bytes();
    parser.parse_with_options(
        &mut |i, _| if i < bytes.len() { &bytes[i..] } else { &[] },
        None,
        Some(ParseOptions::new().progress_callback(&mut progress)),
    )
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
    let Some(tree) = parse(l, src, deadline) else {
        out.timed_out();
        return;
    };
    let language = super::language_name(l);
    let file = out.file_key();
    let mut scopes: Vec<Scope> = Vec::new();
    let mut taken: HashMap<String, u32> = HashMap::new();
    let mut imports: Vec<(Import, u32)> = Vec::new();
    let mut stack = vec![(tree.root_node(), None::<usize>)];
    let mut cursor = tree.walk();
    while let Some((node, scope)) = stack.pop() {
        let sc = scope.map(|i| &scopes[i]);
        let at = At {
            class: sc.is_some_and(|s| s.class),
            top: sc.is_none(),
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
            Act::TypeRef(name) => {
                if let Some(k) = sc.and_then(|s| s.key.clone())
                    && lang::identifier(&name)
                {
                    out.reference(&k, &name, Relation::References, line);
                }
            }
            Act::Import(list) => imports.extend(list.into_iter().map(|i| (i, line))),
        }
        let children: Vec<_> = node.named_children(&mut cursor).collect();
        stack.extend(children.into_iter().rev().map(|c| (c, inner)));
    }
    for (import, line) in imports {
        if let Some(dst) = resolve_import(cfg, ctx, &out.path, &import) {
            out.edge(&file, &dst, Relation::Imports, "tree-sitter", Some(line));
        }
    }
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
        Import::Py { module, level } => {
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
        let ctx = Context {
            manifests: Default::default(),
            walked: Some(Default::default()),
        };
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
}
