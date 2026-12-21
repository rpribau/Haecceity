//! What each grammar's nodes mean (§3.3): definitions (with the symbol kind), containers that
//! qualify the names inside them, calls, type references and imports. One function per
//! language; `code.rs` walks the tree and does the rest the same way for all of them.

use super::Language;
use tree_sitter::Node;

/// What a syntax node contributes.
pub(crate) enum Act {
    None,
    /// A symbol. `class`: the names inside are methods. `prefix`: qualifies the name instead of
    /// the enclosing scope (a Go method's receiver type).
    Def {
        name: String,
        kind: &'static str,
        class: bool,
        prefix: Option<String>,
    },
    /// Qualifies the names inside without being a symbol (a Rust `impl`).
    Container(String),
    Call(String),
    TypeRef(String),
    Import(Vec<Import>),
}

pub(crate) enum Import {
    /// `use a::b` / `extern crate a`: the path's text.
    RustUse(String),
    /// `mod a;`
    RustMod(String),
    /// `import … from "spec"`, `require("spec")`, `export … from "spec"`.
    Js(String),
    Py {
        module: String,
        level: usize,
    },
    Go(String),
    /// `source file` / `. file`
    Bash(String),
    /// `import Module` / `import struct Module.Type`: the module.
    Swift(String),
}

pub(crate) fn grammar(l: Language) -> Option<tree_sitter::Language> {
    Some(match l {
        Language::Rust => tree_sitter_rust::LANGUAGE.into(),
        Language::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Language::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
        Language::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
        Language::Python => tree_sitter_python::LANGUAGE.into(),
        Language::Go => tree_sitter_go::LANGUAGE.into(),
        Language::Bash => tree_sitter_bash::LANGUAGE.into(),
        Language::Swift => tree_sitter_swift::LANGUAGE.into(),
        Language::Markdown => return None,
    })
}

/// Where a node sits: inside a class-like scope (its functions are methods), at module level.
#[derive(Clone, Copy)]
pub(crate) struct At {
    pub class: bool,
    pub top: bool,
}

pub(crate) fn classify(l: Language, node: Node, src: &str, at: At) -> Act {
    match l {
        Language::Rust => rust(node, src, at),
        Language::TypeScript | Language::Tsx | Language::JavaScript => js(node, src, at),
        Language::Python => python(node, src, at),
        Language::Go => go(node, src),
        Language::Bash => bash(node, src),
        Language::Swift => swift(node, src, at),
        Language::Markdown => Act::None,
    }
}

fn text<'s>(node: Node, src: &'s str) -> &'s str {
    node.utf8_text(src.as_bytes()).unwrap_or("")
}

fn field(node: Node, name: &str, src: &str) -> Option<String> {
    node.child_by_field_name(name)
        .map(|n| text(n, src).to_owned())
        .filter(|t| !t.is_empty())
}

fn def(node: Node, src: &str, kind: &'static str, class: bool) -> Act {
    match field(node, "name", src) {
        Some(name) => Act::Def {
            name,
            kind,
            class,
            prefix: None,
        },
        None => Act::None,
    }
}

/// The node is its parent's `name` field (a definition's own name is not a reference).
fn is_name(node: Node) -> bool {
    node.parent()
        .and_then(|p| p.child_by_field_name("name"))
        .is_some_and(|n| n.id() == node.id())
}

fn type_ref(node: Node, src: &str) -> Act {
    if is_name(node) {
        Act::None
    } else {
        Act::TypeRef(text(node, src).to_owned())
    }
}

fn call(node: Node, src: &str, f: &str) -> Act {
    match node
        .child_by_field_name(f)
        .and_then(|c| callee(text(c, src)))
    {
        Some(name) => Act::Call(name),
        None => Act::None,
    }
}

/// The called name: generics removed, the last `::`/`.`/`->` segment, an identifier.
pub(crate) fn callee(text: &str) -> Option<String> {
    let mut plain = String::new();
    let mut depth = 0u32;
    for c in text.replace("->", ".").chars() {
        match c {
            '<' | '[' => depth += 1,
            '>' | ']' => depth = depth.saturating_sub(1),
            c if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let last = plain.rsplit(['.', ':', '?']).next()?.trim();
    identifier(last).then(|| last.to_owned())
}

pub(crate) fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && s.chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && s.chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches(['"', '\'', '`']).to_owned()
}

/// `Foo<T>` / `a::Foo` / `&mut Foo` → `Foo`.
fn type_name(s: &str) -> String {
    let s = s.split('<').next().unwrap_or(s);
    let s = s.rsplit("::").next().unwrap_or(s);
    s.trim_start_matches(['&', '*'])
        .trim_start_matches("mut ")
        .trim()
        .to_owned()
}

fn rust(node: Node, src: &str, at: At) -> Act {
    match node.kind() {
        "function_item" | "function_signature_item" => def(
            node,
            src,
            if at.class { "method" } else { "function" },
            false,
        ),
        "struct_item" => def(node, src, "struct", false),
        "enum_item" => def(node, src, "enum", false),
        "union_item" => def(node, src, "union", false),
        "type_item" => def(node, src, "type", false),
        "const_item" => def(node, src, "const", false),
        "static_item" => def(node, src, "static", false),
        "macro_definition" => def(node, src, "macro", false),
        "trait_item" => def(node, src, "trait", true),
        "mod_item" if node.child_by_field_name("body").is_some() => def(node, src, "module", false),
        "mod_item" => match field(node, "name", src) {
            Some(name) => Act::Import(vec![Import::RustMod(name)]),
            None => Act::None,
        },
        "impl_item" => match field(node, "type", src) {
            Some(t) => Act::Container(type_name(&t)),
            None => Act::None,
        },
        "call_expression" => call(node, src, "function"),
        "type_identifier" => type_ref(node, src),
        "use_declaration" => match field(node, "argument", src) {
            Some(path) => Act::Import(vec![Import::RustUse(path)]),
            None => Act::None,
        },
        "extern_crate_declaration" => match field(node, "name", src) {
            Some(name) => Act::Import(vec![Import::RustUse(name)]),
            None => Act::None,
        },
        _ => Act::None,
    }
}

fn js(node: Node, src: &str, at: At) -> Act {
    match node.kind() {
        "function_declaration" | "generator_function_declaration" | "function_signature" => {
            def(node, src, "function", false)
        }
        "class_declaration" | "abstract_class_declaration" | "class" => {
            def(node, src, "class", true)
        }
        "method_definition" | "method_signature" | "abstract_method_signature" => {
            def(node, src, "method", false)
        }
        "interface_declaration" => def(node, src, "interface", true),
        "type_alias_declaration" => def(node, src, "type", false),
        "enum_declaration" => def(node, src, "enum", false),
        "internal_module" => def(node, src, "namespace", false),
        "variable_declarator" if at.top => {
            let value = node.child_by_field_name("value").map(|v| v.kind());
            if matches!(
                value,
                Some("arrow_function" | "function_expression" | "function" | "generator_function")
            ) {
                def(node, src, "function", false)
            } else {
                Act::None
            }
        }
        "call_expression" => {
            let f = node.child_by_field_name("function");
            let is_import = f.is_some_and(|f| {
                f.kind() == "import" || (f.kind() == "identifier" && text(f, src) == "require")
            });
            if is_import {
                let arg = node
                    .child_by_field_name("arguments")
                    .and_then(|a| a.named_child(0))
                    .filter(|a| a.kind() == "string" || a.kind() == "template_string");
                match arg {
                    Some(a) => Act::Import(vec![Import::Js(unquote(text(a, src)))]),
                    None => Act::None,
                }
            } else {
                call(node, src, "function")
            }
        }
        "new_expression" => call(node, src, "constructor"),
        "import_statement" | "export_statement" => match field(node, "source", src) {
            Some(s) => Act::Import(vec![Import::Js(unquote(&s))]),
            None => Act::None,
        },
        "type_identifier" => type_ref(node, src),
        _ => Act::None,
    }
}

fn python(node: Node, src: &str, at: At) -> Act {
    match node.kind() {
        "function_definition" => def(
            node,
            src,
            if at.class { "method" } else { "function" },
            false,
        ),
        "class_definition" => def(node, src, "class", true),
        "call" => call(node, src, "function"),
        "import_statement" => {
            let mut cursor = node.walk();
            let imports = node
                .children_by_field_name("name", &mut cursor)
                .filter_map(|n| match n.kind() {
                    "dotted_name" => Some(text(n, src).to_owned()),
                    "aliased_import" => field(n, "name", src),
                    _ => None,
                })
                .map(|module| Import::Py { module, level: 0 })
                .collect();
            Act::Import(imports)
        }
        "import_from_statement" => match node.child_by_field_name("module_name") {
            Some(m) => {
                let t = text(m, src);
                let level = t.chars().take_while(|c| *c == '.').count();
                Act::Import(vec![Import::Py {
                    module: t[level..].to_owned(),
                    level,
                }])
            }
            None => Act::None,
        },
        _ => Act::None,
    }
}

fn go(node: Node, src: &str) -> Act {
    match node.kind() {
        "function_declaration" => def(node, src, "function", false),
        "method_declaration" => {
            let receiver = field(node, "receiver", src).map(|r| {
                let r = r.trim_matches(['(', ')']).trim();
                let t = r.rsplit(' ').next().unwrap_or(r);
                type_name(t.split('[').next().unwrap_or(t))
            });
            match field(node, "name", src) {
                Some(name) => Act::Def {
                    name,
                    kind: "method",
                    class: false,
                    prefix: receiver.filter(|r| identifier(r)),
                },
                None => Act::None,
            }
        }
        "type_spec" => {
            let kind = match node.child_by_field_name("type").map(|t| t.kind()) {
                Some("struct_type") => "struct",
                Some("interface_type") => "interface",
                _ => "type",
            };
            def(node, src, kind, false)
        }
        "call_expression" => call(node, src, "function"),
        "import_spec" => match field(node, "path", src) {
            Some(p) => Act::Import(vec![Import::Go(unquote(&p))]),
            None => Act::None,
        },
        "type_identifier" => type_ref(node, src),
        _ => Act::None,
    }
}

fn bash(node: Node, src: &str) -> Act {
    match node.kind() {
        "function_definition" => def(node, src, "function", false),
        "command" => {
            let Some(name) = field(node, "name", src) else {
                return Act::None;
            };
            if name == "source" || name == "." {
                match node.child_by_field_name("argument") {
                    Some(a) => Act::Import(vec![Import::Bash(unquote(text(a, src)))]),
                    None => Act::None,
                }
            } else {
                let ok = !name.is_empty()
                    && name.len() <= 200
                    && name
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
                if ok { Act::Call(name) } else { Act::None }
            }
        }
        _ => Act::None,
    }
}

/// Swift: `class`/`struct`/`enum`/`actor` are one node kind told apart by `declaration_kind`;
/// their bodies hold their methods (`class: true`). An `extension` qualifies its members with the
/// extended type, as a Rust `impl` does. `let`/`var` count at the top level and as `static` (or
/// `class`) members, the Rust `const`/`static` equivalents; stored instance properties are fields.
fn swift(node: Node, src: &str, at: At) -> Act {
    let method = if at.class { "method" } else { "function" };
    match node.kind() {
        "class_declaration" => {
            let kind = match node
                .child_by_field_name("declaration_kind")
                .map(|k| k.kind())
            {
                Some("extension") => {
                    return match field(node, "name", src) {
                        Some(t) => {
                            let t = t.split('<').next().unwrap_or(&t).trim().replace('.', "::");
                            if t.is_empty() {
                                Act::None
                            } else {
                                Act::Container(t)
                            }
                        }
                        None => Act::None,
                    };
                }
                Some("struct") => "struct",
                Some("enum") => "enum",
                Some("actor") => "actor",
                _ => "class",
            };
            def(node, src, kind, true)
        }
        "protocol_declaration" => def(node, src, "protocol", true),
        "function_declaration" | "protocol_function_declaration" => def(node, src, method, false),
        "init_declaration" => Act::Def {
            name: "init".into(),
            kind: method,
            class: false,
            prefix: None,
        },
        "typealias_declaration" => def(node, src, "type", false),
        "property_declaration" => {
            let is_static = || {
                let mut cursor = node.walk();
                node.named_children(&mut cursor)
                    .filter(|c| c.kind() == "modifiers")
                    .any(|m| {
                        text(m, src)
                            .split_whitespace()
                            .any(|w| w == "static" || w == "class")
                    })
            };
            if !(at.top || (at.class && is_static())) {
                return Act::None;
            }
            let name = node
                .child_by_field_name("name")
                .and_then(|p| p.child_by_field_name("bound_identifier"))
                .map(|n| text(n, src).to_owned());
            let mut cursor = node.walk();
            let kind = match node
                .named_children(&mut cursor)
                .find(|c| c.kind() == "value_binding_pattern")
                .map(|b| text(b, src))
            {
                Some("let") => "const",
                _ => "variable",
            };
            match name {
                Some(name) if !name.is_empty() => Act::Def {
                    name,
                    kind,
                    class: false,
                    prefix: None,
                },
                _ => Act::None,
            }
        }
        "call_expression" => match node.named_child(0).and_then(|f| callee(text(f, src))) {
            Some(name) => Act::Call(name),
            None => Act::None,
        },
        "type_identifier" => type_ref(node, src),
        "import_declaration" => {
            let mut cursor = node.walk();
            let module = node
                .named_children(&mut cursor)
                .find(|c| c.kind() == "identifier")
                .and_then(|i| text(i, src).split('.').next().map(str::trim))
                .filter(|m| identifier(m));
            match module {
                Some(m) => Act::Import(vec![Import::Swift(m.to_owned())]),
                None => Act::None,
            }
        }
        _ => Act::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callee_names() {
        assert_eq!(callee("foo").as_deref(), Some("foo"));
        assert_eq!(callee("Store::open").as_deref(), Some("open"));
        assert_eq!(callee("self.items.push").as_deref(), Some("push"));
        assert_eq!(callee("Vec::<u8>::new").as_deref(), Some("new"));
        assert_eq!(callee("a?.b").as_deref(), Some("b"));
        assert_eq!(callee("p->q").as_deref(), Some("q"));
        assert_eq!(callee("(x)"), None);
        assert_eq!(callee("fmt.Println").as_deref(), Some("Println"));
    }

    #[test]
    fn type_names() {
        assert_eq!(type_name("Foo<T>"), "Foo");
        assert_eq!(type_name("a::b::Foo"), "Foo");
        assert_eq!(type_name("*Server"), "Server");
    }
}
