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
    /// Calls inside a Rust macro's arguments, with each one's line offset from the macro's.
    MacroCalls(Vec<(String, u32)>),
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
        /// What `from module import …` names (`*` for all of it); empty for `import module`.
        names: Vec<String>,
    },
    Go(String),
    /// `source file` / `. file`
    Bash(String),
    /// `import Module` / `import struct Module.Type`: the module.
    Swift(String),
    /// `#include "spec"` / `#include <spec>`: the spec without its quotes or brackets.
    Include(String),
    /// `using A.B;` / `using static A.B;` / `using X = A.B;`: the namespace or type.
    CSharp(String),
    /// Java and Kotlin `import a.b.C`: the dotted name.
    Jvm(String),
    /// Ruby `require "path"` / `require_relative "path"`.
    Ruby {
        path: String,
        relative: bool,
    },
    /// PHP `use A\B\C;`: the full name.
    PhpUse(String),
    /// PHP `require 'path'` / `require __DIR__ . '/path'` (and `include`): the path.
    PhpFile(String),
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
        Language::C => tree_sitter_c::LANGUAGE.into(),
        Language::Cpp => tree_sitter_cpp::LANGUAGE.into(),
        Language::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
        Language::Java => tree_sitter_java::LANGUAGE.into(),
        Language::Kotlin => tree_sitter_kotlin_ng::LANGUAGE.into(),
        Language::Ruby => tree_sitter_ruby::LANGUAGE.into(),
        // The grammar of a file that starts as text and opens with `<?php`.
        Language::Php => tree_sitter_php::LANGUAGE_PHP.into(),
        Language::Markdown => return None,
    })
}

/// Where a node sits: inside a class-like scope (its functions are methods), at module level, and
/// under which node.
#[derive(Clone, Copy)]
pub(crate) struct At<'t> {
    pub class: bool,
    pub top: bool,
    pub parent: Option<Node<'t>>,
}

pub(crate) fn classify(l: Language, node: Node, src: &str, at: At) -> Act {
    match l {
        Language::Rust => rust(node, src, at),
        Language::TypeScript | Language::Tsx | Language::JavaScript => js(node, src, at),
        Language::Python => python(node, src, at),
        Language::Go => go(node, src, at),
        Language::Bash => bash(node, src),
        Language::Swift => swift(node, src, at),
        Language::C => c_family(node, src, at, false),
        Language::Cpp => c_family(node, src, at, true),
        Language::CSharp => csharp(node, src, at),
        Language::Java => java(node, src, at),
        Language::Kotlin => kotlin(node, src, at),
        Language::Ruby => ruby(node, src, at),
        Language::Php => php(node, src, at),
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
fn is_name(node: Node, at: At) -> bool {
    at.parent
        .and_then(|p| p.child_by_field_name("name"))
        .is_some_and(|n| n.id() == node.id())
}

fn type_ref(node: Node, src: &str, at: At) -> Act {
    if is_name(node, at) {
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

/// Nested macros read inside one macro's arguments, at most.
const MACRO_DEPTH: u32 = 8;

/// The calls inside a Rust macro's arguments (`println!("{}", open(x))` → `open`): the token
/// tree, with its own delimiters, parsed as an expression inside a function body; a macro whose
/// arguments do not parse as expressions (a DSL, `macro_rules!` patterns) gives none. Nested
/// macros are read the same way, iteratively, at most [`MACRO_DEPTH`] deep, so a hostile file
/// costs at most that many parses of its own bytes.
fn macro_calls(node: Node, src: &str) -> Vec<(String, u32)> {
    let Some(tree) = (0..node.named_child_count())
        .filter_map(|i| node.named_child(i as u32))
        .find(|c| c.kind() == "token_tree")
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut parser = tree_sitter::Parser::new();
    if parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .is_err()
    {
        return out;
    }
    let base = node.start_position().row as u32;
    // (argument text, its first line's offset from the macro's, depth)
    let mut todo = vec![(
        text(tree, src).to_owned(),
        tree.start_position().row as u32 - base,
        1,
    )];
    while let Some((args, row, depth)) = todo.pop() {
        // One line of wrapper before the text, so rows inside it are the text's own.
        let wrapped = format!("fn f() {{\n{args};\n}}");
        let Some(parsed) = parser.parse(&wrapped, None) else {
            continue;
        };
        if parsed.root_node().has_error() {
            continue;
        }
        let mut stack = vec![parsed.root_node()];
        let mut cursor = parsed.walk();
        while let Some(n) = stack.pop() {
            let at = row + (n.start_position().row as u32).saturating_sub(1);
            match n.kind() {
                "call_expression" => {
                    if let Act::Call(name) = call(n, &wrapped, "function") {
                        out.push((name, at));
                    }
                }
                "macro_invocation" if depth < MACRO_DEPTH => {
                    if let Some(t) = (0..n.named_child_count())
                        .filter_map(|i| n.named_child(i as u32))
                        .find(|c| c.kind() == "token_tree")
                    {
                        let at = row + (t.start_position().row as u32).saturating_sub(1);
                        todo.push((text(t, &wrapped).to_owned(), at, depth + 1));
                    }
                }
                _ => {}
            }
            stack.extend(n.named_children(&mut cursor));
        }
    }
    out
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
        "macro_invocation" => match macro_calls(node, src) {
            calls if calls.is_empty() => Act::None,
            calls => Act::MacroCalls(calls),
        },
        "type_identifier" => type_ref(node, src, at),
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
        "type_identifier" => type_ref(node, src, at),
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
                .map(|module| Import::Py {
                    module,
                    level: 0,
                    names: Vec::new(),
                })
                .collect();
            Act::Import(imports)
        }
        "import_from_statement" => match node.child_by_field_name("module_name") {
            Some(m) => {
                let t = text(m, src);
                let level = t.chars().take_while(|c| *c == '.').count();
                let mut cursor = node.walk();
                let mut names: Vec<String> = node
                    .children_by_field_name("name", &mut cursor)
                    .filter_map(|n| match n.kind() {
                        "aliased_import" => field(n, "name", src),
                        _ => Some(text(n, src).to_owned()),
                    })
                    .collect();
                if names.is_empty() {
                    names.push("*".into());
                }
                Act::Import(vec![Import::Py {
                    module: t[level..].to_owned(),
                    level,
                    names,
                }])
            }
            None => Act::None,
        },
        _ => Act::None,
    }
}

fn go(node: Node, src: &str, at: At) -> Act {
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
        "type_identifier" => type_ref(node, src, at),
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
        "type_identifier" => type_ref(node, src, at),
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

/// The name a C/C++ declarator declares when it declares a function: through pointer,
/// reference and parenthesised declarators to the `function_declarator`, then its own
/// `declarator` (an identifier, a field name, `A::b`, `~T`, `operator+`). `None` for a variable.
fn function_name(declarator: Node, src: &str) -> Option<String> {
    let mut d = declarator;
    for _ in 0..16 {
        match d.kind() {
            "function_declarator" => {
                let name = text(d.child_by_field_name("declarator")?, src);
                let name: String = name.split_whitespace().collect();
                return (!name.is_empty()).then_some(name);
            }
            "pointer_declarator"
            | "reference_declarator"
            | "parenthesized_declarator"
            | "attributed_declarator" => {
                d = d
                    .child_by_field_name("declarator")
                    .or_else(|| d.named_child(0))?;
            }
            _ => return None,
        }
    }
    None
}

/// A function or method of C/C++: `A::B::f` becomes the name `f` with the prefix `A::B` (template
/// arguments dropped), as a Go method's receiver does; a qualified definition is a `method`. A
/// GoogleTest `TEST(Suite, Name)` (and `TEST_F`, `TEST_P`, `TYPED_TEST`) is the test `Suite.Name`.
fn c_function(node: Node, src: &str, at: At, declarator: Node) -> Act {
    let Some(full) = function_name(declarator, src) else {
        return Act::None;
    };
    let mut plain = String::new();
    let mut depth = 0u32;
    for c in full.chars() {
        match c {
            '<' if !plain.ends_with("operator") => depth += 1,
            '>' if depth > 0 => depth -= 1,
            c if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let (prefix, name) = match plain.rsplit_once("::") {
        Some((p, n)) if !p.is_empty() && !n.is_empty() => (Some(p.to_owned()), n.to_owned()),
        _ => (None, plain),
    };
    if prefix.is_none()
        && matches!(
            name.as_str(),
            "TEST" | "TEST_F" | "TEST_P" | "TYPED_TEST" | "TYPED_TEST_P"
        )
        && node.kind() == "function_definition"
    {
        let params = (declarator.child_by_field_name("parameters"))
            .or_else(|| declarator.named_child(0)?.child_by_field_name("parameters"))
            .map(|p| text(p, src))
            .unwrap_or("");
        let parts: Vec<&str> = params
            .trim_matches(['(', ')'])
            .split(',')
            .map(str::trim)
            .collect();
        if let [suite, test] = parts.as_slice()
            && identifier(suite)
            && identifier(test)
        {
            return Act::Def {
                name: format!("{suite}.{test}"),
                kind: "test",
                class: false,
                prefix: None,
            };
        }
    }
    let kind = if at.class || prefix.is_some() {
        "method"
    } else {
        "function"
    };
    Act::Def {
        name,
        kind,
        class: false,
        prefix,
    }
}

/// C and C++ (`cpp`): functions and their prototypes (a declaration is a symbol too: a header's
/// API), `struct`/`union`/`enum` with a body, C++ `class`, `namespace`, `typedef` and `using X =`,
/// function-like macros, calls, type references and `#include`. A C++ `struct` or `class` holds
/// methods; a C `struct` holds fields only.
fn c_family(node: Node, src: &str, at: At, cpp: bool) -> Act {
    let tagged = |kind: &'static str, class: bool| {
        if node.child_by_field_name("body").is_some() {
            def(node, src, kind, class)
        } else {
            match field(node, "name", src) {
                Some(n) => Act::TypeRef(type_name(&n)),
                None => Act::None,
            }
        }
    };
    match node.kind() {
        "function_definition" | "declaration" | "field_declaration" => {
            match node.child_by_field_name("declarator") {
                Some(d) => c_function(node, src, at, d),
                None => Act::None,
            }
        }
        "struct_specifier" => tagged("struct", cpp),
        "class_specifier" => tagged("class", true),
        "union_specifier" => tagged("union", cpp),
        "enum_specifier" => tagged("enum", false),
        "namespace_definition" => def(node, src, "namespace", false),
        "type_definition" => match node.child_by_field_name("declarator") {
            Some(d) if d.kind() == "type_identifier" => Act::Def {
                name: text(d, src).to_owned(),
                kind: "type",
                class: false,
                prefix: None,
            },
            _ => Act::None,
        },
        "alias_declaration" => def(node, src, "type", false),
        "preproc_function_def" => def(node, src, "macro", false),
        "call_expression" => call(node, src, "function"),
        "new_expression" => call(node, src, "type"),
        "type_identifier" => {
            // A typedef's own name is its declarator, not a reference.
            let own = at.parent.is_some_and(|p| {
                p.kind() == "type_definition"
                    && p.child_by_field_name("declarator")
                        .is_some_and(|d| d.id() == node.id())
            });
            if own {
                Act::None
            } else {
                type_ref(node, src, at)
            }
        }
        "preproc_include" => {
            let spec = node.child_by_field_name("path").map(|p| {
                let t = text(p, src).trim();
                t.trim_matches(['"', '<', '>']).trim().to_owned()
            });
            match spec {
                Some(s) if !s.is_empty() => Act::Import(vec![Import::Include(s)]),
                _ => Act::None,
            }
        }
        _ => Act::None,
    }
}

/// C#: namespaces (block and file-scoped) qualify their types; classes, structs, records and
/// interfaces hold methods, constructors (named after the type, as written), properties and
/// local functions; `new T(…)` is a call to `T`; a `using` names a namespace.
fn csharp(node: Node, src: &str, at: At) -> Act {
    match node.kind() {
        "namespace_declaration" | "file_scoped_namespace_declaration" => {
            def(node, src, "namespace", false)
        }
        "class_declaration" => def(node, src, "class", true),
        "struct_declaration" => def(node, src, "struct", true),
        "record_declaration" => def(node, src, "record", true),
        "interface_declaration" => def(node, src, "interface", true),
        "enum_declaration" => def(node, src, "enum", false),
        "delegate_declaration" => def(node, src, "type", false),
        "method_declaration" | "constructor_declaration" => def(node, src, "method", false),
        "property_declaration" => def(node, src, "property", false),
        "local_function_statement" => def(
            node,
            src,
            if at.class { "method" } else { "function" },
            false,
        ),
        "invocation_expression" => call(node, src, "function"),
        "object_creation_expression" => call(node, src, "type"),
        "identifier" => {
            // C# has no type-identifier node: a type is an identifier in a `type` field or a
            // base list.
            let Some(p) = at.parent else {
                return Act::None;
            };
            let is_type = p.kind() == "base_list"
                || p.child_by_field_name("type")
                    .is_some_and(|t| t.id() == node.id());
            if is_type && p.kind() != "object_creation_expression" {
                Act::TypeRef(text(node, src).to_owned())
            } else {
                Act::None
            }
        }
        "using_directive" => {
            let alias = node.child_by_field_name("name").map(|n| n.id());
            let mut cursor = node.walk();
            let target = node
                .named_children(&mut cursor)
                .filter(|c| Some(c.id()) != alias)
                .find(|c| matches!(c.kind(), "qualified_name" | "identifier"))
                .map(|c| text(c, src).split_whitespace().collect::<String>());
            match target {
                Some(t) if !t.is_empty() => Act::Import(vec![Import::CSharp(t)]),
                _ => Act::None,
            }
        }
        _ => Act::None,
    }
}

/// `package a.b;` (Java, Kotlin) and `namespace A\B;` (PHP, without a body): the rest of the file
/// is in it, not under it.
pub(crate) fn names_the_file(l: Language, node: Node) -> bool {
    match l {
        Language::Java => node.kind() == "package_declaration",
        Language::Kotlin => node.kind() == "package_header",
        Language::Php => {
            node.kind() == "namespace_definition" && node.child_by_field_name("body").is_none()
        }
        _ => false,
    }
}

/// The Kotlin grammar wants a line end or a `;` after a class member, so `interface A { fun b() }`
/// on one line is an error to it. This text, of the same length, has that `;` in place of the
/// space before each `}` (not in an empty `{ }`); names and lines are still read from the source.
pub(crate) fn kotlin_ended(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(i) = rest.find(" }") {
        out.push_str(&rest[..i]);
        let empty = out.trim_end().ends_with('{');
        out.push_str(if empty { " }" } else { ";}" });
        rest = &rest[i + 2..];
    }
    out + rest
}

fn named<'t>(node: Node<'t>, kinds: &[&str]) -> Option<Node<'t>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find(|c| kinds.contains(&c.kind()))
}

fn last_named(node: Node) -> Option<Node> {
    node.named_child((node.named_child_count() as u32).checked_sub(1)?)
}

fn symbol(name: String, kind: &'static str, class: bool, prefix: Option<String>) -> Act {
    if name.is_empty() {
        return Act::None;
    }
    Act::Def {
        name,
        kind,
        class,
        prefix,
    }
}

/// Whether one of a declaration's `annotation`s (nodes of these kinds, in its `modifiers`) is
/// `@Test`, however it is qualified.
fn is_test(node: Node, src: &str, annotations: &[&str]) -> bool {
    let Some(modifiers) = named(node, &["modifiers"]) else {
        return false;
    };
    let mut cursor = modifiers.walk();
    modifiers
        .named_children(&mut cursor)
        .filter(|a| annotations.contains(&a.kind()))
        .any(|a| {
            let name = text(a, src).trim_start_matches('@');
            let name = name.split('(').next().unwrap_or(name).trim();
            name.rsplit('.').next() == Some("Test")
        })
}

/// Java: the package qualifies the file's types; classes, interfaces, enums, records and
/// `@interface`s hold methods and constructors (named after the type, as written); a method with
/// `@Test` is a test; `new T(…)` is a call to `T`. Fields are not symbols.
fn java(node: Node, src: &str, at: At) -> Act {
    match node.kind() {
        "package_declaration" => match named(node, &["scoped_identifier", "identifier"]) {
            Some(n) => symbol(squeezed(n, src), "namespace", false, None),
            None => Act::None,
        },
        "class_declaration" => def(node, src, "class", true),
        "interface_declaration" => def(node, src, "interface", true),
        "annotation_type_declaration" => def(node, src, "annotation", true),
        "enum_declaration" => def(node, src, "enum", true),
        "record_declaration" => def(node, src, "record", true),
        "method_declaration" => {
            let test = is_test(node, src, &["marker_annotation", "annotation"]);
            def(node, src, if test { "test" } else { "method" }, false)
        }
        "constructor_declaration" | "compact_constructor_declaration" => {
            def(node, src, "method", false)
        }
        "method_invocation" => call(node, src, "name"),
        "object_creation_expression" => call(node, src, "type"),
        // The packages of `a.b.C` are type identifiers too: only its last part is the type.
        "type_identifier"
            if at.parent.is_some_and(|p| {
                p.kind() == "scoped_type_identifier"
                    && last_named(p).is_some_and(|n| n.id() != node.id())
            }) =>
        {
            Act::None
        }
        "type_identifier" => type_ref(node, src, at),
        "import_declaration" => match named(node, &["scoped_identifier"]) {
            Some(n) => Act::Import(vec![Import::Jvm(squeezed(n, src))]),
            None => Act::None,
        },
        _ => Act::None,
    }
}

/// A node's text without white space (`a . b` is `a.b`).
fn squeezed(node: Node, src: &str) -> String {
    text(node, src).split_whitespace().collect()
}

/// Kotlin: the package qualifies the file; classes, interfaces, enums and `object`s hold methods,
/// a companion object's are its class's own; an extension function is a method under its
/// receiver's type; a function with `@Test` is a test; `T(…)` is a call to `T`.
fn kotlin(node: Node, src: &str, at: At) -> Act {
    match node.kind() {
        "package_header" => match named(node, &["qualified_identifier", "identifier"]) {
            Some(n) => symbol(squeezed(n, src), "namespace", false, None),
            None => Act::None,
        },
        "class_declaration" => {
            let interface = (0..node.child_count())
                .filter_map(|i| node.child(i))
                .any(|c| c.kind() == "interface");
            let is_enum = named(node, &["modifiers"])
                .is_some_and(|m| text(m, src).split_whitespace().any(|w| w == "enum"));
            let kind = match (interface, is_enum) {
                (true, _) => "interface",
                (_, true) => "enum",
                _ => "class",
            };
            def(node, src, kind, true)
        }
        "object_declaration" => def(node, src, "object", true),
        "function_declaration" => {
            let Some(name) = node.child_by_field_name("name") else {
                return Act::None;
            };
            let receiver = {
                let mut cursor = node.walk();
                node.named_children(&mut cursor)
                    .take_while(|c| c.id() != name.id())
                    .find(|c| matches!(c.kind(), "user_type" | "nullable_type"))
                    .map(|t| type_name(text(t, src)).trim_end_matches('?').to_owned())
                    .and_then(|t| t.rsplit('.').next().map(str::to_owned))
                    .filter(|t| identifier(t))
            };
            let kind = if is_test(node, src, &["annotation"]) {
                "test"
            } else if at.class || receiver.is_some() {
                "method"
            } else {
                "function"
            };
            let name = text(name, src).trim_matches('`').to_owned();
            symbol(name, kind, false, receiver)
        }
        "type_alias" => match field(node, "type", src) {
            Some(name) => symbol(name, "type", false, None),
            None => Act::None,
        },
        "call_expression" => {
            // `a.b().c()`: the last part of the callee, whose text is the whole chain.
            let callee = node.named_child(0).and_then(|c| match c.kind() {
                "navigation_expression" => last_named(c),
                _ => Some(c),
            });
            match callee.filter(|c| c.kind() == "identifier") {
                Some(c) => Act::Call(text(c, src).trim_matches('`').to_owned()),
                None => Act::None,
            }
        }
        "user_type" => {
            let mut cursor = node.walk();
            let name = node
                .named_children(&mut cursor)
                .filter(|c| c.kind() == "identifier")
                .last();
            match name {
                Some(n) => Act::TypeRef(text(n, src).to_owned()),
                None => Act::None,
            }
        }
        "import" => match named(node, &["qualified_identifier"]) {
            Some(n) => Act::Import(vec![Import::Jvm(squeezed(n, src))]),
            None => Act::None,
        },
        _ => Act::None,
    }
}

/// A Ruby string's text when nothing in it is computed.
fn ruby_string(node: Node, src: &str) -> Option<String> {
    if node.kind() != "string" || node.named_child_count() != 1 {
        return None;
    }
    let content = node
        .named_child(0)
        .filter(|c| c.kind() == "string_content")?;
    Some(text(content, src).to_owned())
}

/// Ruby: modules and classes (`class A::B` is `B` under `A`) hold methods, `def self.x` too; a
/// `def test_x` in a class, `test "…" do` and `it "…" do` are tests; `T.new` is a call to `T`. A
/// call written without arguments or a receiver looks like a variable and is not read.
fn ruby(node: Node, src: &str, at: At) -> Act {
    match node.kind() {
        "module" | "class" => {
            let kind = if node.kind() == "class" {
                "class"
            } else {
                "namespace"
            };
            let name = field(node, "name", src).unwrap_or_default();
            let name = name.trim_start_matches("::");
            match name.rsplit_once("::") {
                Some((prefix, name)) => symbol(name.into(), kind, true, Some(prefix.into())),
                None => symbol(name.into(), kind, true, None),
            }
        }
        "method" | "singleton_method" => {
            let name = field(node, "name", src).unwrap_or_default();
            let kind = match at.class {
                true if name.starts_with("test_") => "test",
                true => "method",
                false => "function",
            };
            symbol(name, kind, false, None)
        }
        "call" => {
            let Some(method) = field(node, "method", src) else {
                return Act::None;
            };
            let receiver = node.child_by_field_name("receiver");
            let first = (node.child_by_field_name("arguments"))
                .and_then(|a| a.named_child(0))
                .and_then(|a| ruby_string(a, src));
            match (method.as_str(), receiver, first) {
                ("require" | "require_relative", None, Some(path)) => {
                    let relative = method == "require_relative";
                    Act::Import(vec![Import::Ruby { path, relative }])
                }
                ("test" | "it", None, Some(what))
                    if node.child_by_field_name("block").is_some() =>
                {
                    let line = what.lines().next().unwrap_or("").trim();
                    symbol(super::cap(line, 200), "test", false, None)
                }
                ("new", Some(of), _) if matches!(of.kind(), "constant" | "scope_resolution") => {
                    match callee(text(of, src)) {
                        Some(name) => Act::Call(name),
                        None => Act::None,
                    }
                }
                _ if identifier(method.trim_end_matches(['?', '!'])) => Act::Call(method),
                _ => Act::None,
            }
        }
        // `A::B`: its last part is the constant meant.
        "constant" | "scope_resolution"
            if at.parent.is_some_and(|p| p.kind() == "scope_resolution") =>
        {
            Act::None
        }
        "constant" => type_ref(node, src, at),
        "scope_resolution" if !is_name(node, at) => match field(node, "name", src) {
            Some(name) => Act::TypeRef(name),
            None => Act::None,
        },
        _ => Act::None,
    }
}

/// The last name of a PHP `name` or `qualified_name` (`\A\B\c` is `c`).
fn php_name(node: Node, src: &str) -> Option<String> {
    match node.kind() {
        "name" => Some(text(node, src).to_owned()),
        "qualified_name" => (text(node, src).rsplit('\\').next())
            .map(|n| n.trim().to_owned())
            .filter(|n| identifier(n)),
        _ => None,
    }
}

/// The path of a `require`: a literal string, or `__DIR__ . '/…'`.
fn php_path(mut node: Node, src: &str) -> Option<String> {
    while node.kind() == "parenthesized_expression" {
        node = node.named_child(0)?;
    }
    let literal = |n: Node| {
        let plain = matches!(n.kind(), "string" | "encapsed_string") && n.named_child_count() == 1;
        let content = n.named_child(0).filter(|c| c.kind() == "string_content")?;
        plain.then(|| text(content, src).to_owned())
    };
    if node.kind() == "binary_expression" {
        let left = node.child_by_field_name("left")?;
        let right = literal(node.child_by_field_name("right")?)?;
        return (text(left, src) == "__DIR__" && right.starts_with('/'))
            .then(|| format!(".{right}"));
    }
    literal(node).filter(|p| !p.starts_with('/'))
}

/// PHP: a namespace qualifies what is in it; classes, interfaces, traits and enums hold methods;
/// a method named `test…` or with `#[Test]` is a test; `new T(…)` is a call to `T`.
fn php(node: Node, src: &str, at: At) -> Act {
    let called = |n: Option<Node>| match n.and_then(|n| php_name(n, src)) {
        Some(name) => Act::Call(name),
        None => Act::None,
    };
    match node.kind() {
        "namespace_definition" => def(node, src, "namespace", false),
        "class_declaration" => def(node, src, "class", true),
        "interface_declaration" => def(node, src, "interface", true),
        "trait_declaration" => def(node, src, "trait", true),
        "enum_declaration" => def(node, src, "enum", true),
        "function_definition" => def(node, src, "function", false),
        "method_declaration" => {
            let marked = || {
                let list = node.child_by_field_name("attributes")?;
                let mut cursor = list.walk();
                let groups: Vec<Node> = list.named_children(&mut cursor).collect();
                (groups.iter())
                    .flat_map(|g| g.named_children(&mut cursor).collect::<Vec<_>>())
                    .filter_map(|a| php_name(a.named_child(0)?, src))
                    .find(|n| n == "Test")
            };
            let named = field(node, "name", src).is_some_and(|n| n.starts_with("test"));
            let test = named || marked().is_some();
            def(node, src, if test { "test" } else { "method" }, false)
        }
        "function_call_expression" => called(node.child_by_field_name("function")),
        "member_call_expression" | "nullsafe_member_call_expression" | "scoped_call_expression" => {
            called(node.child_by_field_name("name"))
        }
        "object_creation_expression" => called(node.named_child(0)),
        "name" | "qualified_name" => {
            let is_type = at.parent.is_some_and(|p| {
                matches!(
                    p.kind(),
                    "named_type"
                        | "base_clause"
                        | "class_interface_clause"
                        | "use_declaration"
                        | "scoped_call_expression"
                )
            });
            match php_name(node, src).filter(|_| is_type && !is_name(node, at)) {
                Some(name) => Act::TypeRef(name),
                None => Act::None,
            }
        }
        "namespace_use_declaration" => {
            let of_types = |n: Node| {
                (0..n.child_count())
                    .filter_map(|i| n.child(i))
                    .all(|c| !matches!(c.kind(), "function" | "const"))
            };
            if !of_types(node) {
                return Act::None;
            }
            // `use A\{B, C as D};`
            let prefix = named(node, &["namespace_name"]).map(|n| format!("{}\\", text(n, src)));
            let list = node.child_by_field_name("body").unwrap_or(node);
            let mut cursor = list.walk();
            let uses = list
                .named_children(&mut cursor)
                .filter(|c| c.kind() == "namespace_use_clause" && of_types(*c))
                .filter_map(|c| {
                    let name = text(c.named_child(0)?, src).trim_start_matches('\\');
                    let prefix = prefix.as_deref().unwrap_or("").trim_start_matches('\\');
                    Some(Import::PhpUse(format!("{prefix}{name}")))
                })
                .collect();
            Act::Import(uses)
        }
        "require_expression"
        | "require_once_expression"
        | "include_expression"
        | "include_once_expression" => match node.named_child(0).and_then(|p| php_path(p, src)) {
            Some(p) => Act::Import(vec![Import::PhpFile(p)]),
            None => Act::None,
        },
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
