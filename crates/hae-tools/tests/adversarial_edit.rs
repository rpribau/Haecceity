//! `edit` on realistic sources in C, C++, C#, Python, Rust and Go: tabs vs spaces, CRLF, BOM,
//! unicode, repeated blocks, very long lines and large files.

mod common;

use std::time::{Duration, Instant};

use common::{Fixture, read};
use hae_tools::ToolError;
use hae_tools::builtin::EditTool;
use serde_json::{Value, json};

async fn edit(fx: &Fixture, file: &str, old: &str, new: &str) -> Result<Value, ToolError> {
    edit_all(fx, file, old, new, false).await
}

async fn edit_all(
    fx: &Fixture,
    file: &str,
    old: &str,
    new: &str,
    all: bool,
) -> Result<Value, ToolError> {
    fx.run(
        &EditTool,
        json!({"filePath": fx.path(file), "oldString": old, "newString": new, "replaceAll": all}),
    )
    .await
    .map(|o| o.metadata)
}

const C_TABS: &str = "#include <stdio.h>\n\nint main(void) {\n\tint x = 1;\n\tif (x) {\n\t\tprintf(\"%d\\n\", x);\n\t}\n\treturn 0;\n}\n";

#[tokio::test]
async fn c_with_tabs_exact_and_space_indented_old_string() {
    let fx = Fixture::new();
    let path = fx.write("main.c", C_TABS);
    edit(&fx, "main.c", "\tint x = 1;", "\tint x = 2;")
        .await
        .unwrap();
    assert!(read(&path).contains("\n\tint x = 2;\n"));
    // the model re-typed the tab-indented block with spaces: the fallback still finds it
    edit(
        &fx,
        "main.c",
        "    if (x) {\n        printf(\"%d\\n\", x);\n    }",
        "\tif (x > 1) {\n\t\tprintf(\"%d\\n\", x);\n\t}",
    )
    .await
    .unwrap();
    let text = read(&path);
    assert!(text.contains("\tif (x > 1) {\n\t\tprintf"), "{text}");
    assert!(text.ends_with("\treturn 0;\n}\n"), "{text}");
}

#[tokio::test]
async fn cpp_crlf_is_preserved_for_multiline_edits() {
    let fx = Fixture::new();
    let src =
        "#include <iostream>\r\n\r\nint main() {\r\n  std::cout << \"hi\";\r\n  return 0;\r\n}\r\n";
    let path = fx.write("main.cpp", src);
    edit(
        &fx,
        "main.cpp",
        "  std::cout << \"hi\";\n  return 0;",
        "  std::cout << \"bye\" << std::endl;\n  return 1;",
    )
    .await
    .unwrap();
    assert_eq!(
        read(&path),
        "#include <iostream>\r\n\r\nint main() {\r\n  std::cout << \"bye\" << std::endl;\r\n  return 1;\r\n}\r\n"
    );
}

#[tokio::test]
async fn csharp_bom_and_crlf_are_preserved() {
    let fx = Fixture::new();
    let src = "\u{feff}using System;\r\n\r\nclass P {\r\n    static void Main() => Console.WriteLine(\"a\");\r\n}\r\n";
    let path = fx.write("P.cs", src);
    edit(&fx, "P.cs", "WriteLine(\"a\")", "WriteLine(\"b\")")
        .await
        .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "BOM lost");
    assert_eq!(
        String::from_utf8(bytes).unwrap(),
        src.replace("WriteLine(\"a\")", "WriteLine(\"b\")")
    );
}

/// T1-010: one stray CRLF line makes the whole file come back CRLF: an edit of a single line
/// rewrites the line ending of every other line.
#[tokio::test]
async fn mixed_line_endings_only_change_the_edited_line() {
    let fx = Fixture::new();
    let src = "a = 1\nb = 2\r\nc = 3\nd = 4\n";
    let path = fx.write("mixed.py", src);
    edit(&fx, "mixed.py", "c = 3", "c = 30").await.unwrap();
    assert_eq!(read(&path), "a = 1\nb = 2\r\nc = 30\nd = 4\n");
}

#[tokio::test]
async fn python_unicode_and_typographic_quotes() {
    let fx = Fixture::new();
    let src = "# -*- coding: utf-8 -*-\ndef greet():\n    print(\"héllo wörld 🌍\")  # ünïcödé\n    return “quoted”\n";
    let path = fx.write("greet.py", src);
    edit(&fx, "greet.py", "héllo wörld 🌍", "こんにちは 🌏")
        .await
        .unwrap();
    // ASCII quotes from the model match the file's curly quotes; the rest of the line survives
    edit(&fx, "greet.py", "return \"quoted\"", "return \"plain\"")
        .await
        .unwrap();
    assert_eq!(
        read(&path),
        "# -*- coding: utf-8 -*-\ndef greet():\n    print(\"こんにちは 🌏\")  # ünïcödé\n    return \"plain\"\n"
    );
}

#[tokio::test]
async fn python_nbsp_inside_a_line_maps_back_to_the_right_bytes() {
    let fx = Fixture::new();
    // a non-breaking space (2 bytes) before the match shifts byte offsets vs char offsets
    let src = "x\u{a0}=\u{a0}1; y = “é” + 'z'\n";
    let path = fx.write("nbsp.py", src);
    edit(&fx, "nbsp.py", "x = 1;", "x = 2;").await.unwrap();
    assert_eq!(read(&path), "x = 2; y = “é” + 'z'\n");
}

const RUST_REPEATED: &str = "impl A {\n    fn f(&self) -> u32 {\n        42\n    }\n}\n\nimpl B {\n    fn f(&self) -> u32 {\n        42\n    }\n}\n";

#[tokio::test]
async fn rust_repeated_blocks_need_context_or_replace_all() {
    let fx = Fixture::new();
    let path = fx.write("lib.rs", RUST_REPEATED);
    let err = edit(
        &fx,
        "lib.rs",
        "    fn f(&self) -> u32 {\n        42\n    }",
        "x",
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("multiple matches"), "{err}");
    assert_eq!(
        read(&path),
        RUST_REPEATED,
        "a failed edit must not touch the file"
    );
    // fuzzy fallbacks must not pick one of two identical blocks either
    let err = edit(&fx, "lib.rs", "  fn f(&self) -> u32 {\n      42\n  }", "x")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("multiple matches"), "{err}");
    let meta = edit_all(&fx, "lib.rs", "        42", "        43", true)
        .await
        .unwrap();
    assert_eq!(meta["replacements"], 2);
    assert_eq!(read(&path), RUST_REPEATED.replace("42", "43"));
    // context makes it unique
    edit(
        &fx,
        "lib.rs",
        "impl B {\n    fn f(&self) -> u32 {\n        43",
        "impl B {\n    fn f(&self) -> u32 {\n        44",
    )
    .await
    .unwrap();
    assert!(read(&path).contains("impl A {\n    fn f(&self) -> u32 {\n        43"));
}

#[tokio::test]
async fn go_very_long_line() {
    let fx = Fixture::new();
    let long: String = (0..20_000).map(|i| format!("\"k{i}\", ")).collect();
    let src = format!(
        "package main\n\nvar keys = []string{{{long}\"needle\", {long}}}\n\nfunc main() {{}}\n"
    );
    let path = fx.write("keys.go", &src);
    let start = Instant::now();
    edit(&fx, "keys.go", "\"needle\"", "\"found\"")
        .await
        .unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(read(&path), src.replace("\"needle\"", "\"found\""));
}

fn big_c_file(functions: usize) -> String {
    (0..functions)
        .map(|i| format!("int f{i}(int a) {{\n\tint b = a * {i};\n\treturn b + 1;\n}}\n\n"))
        .collect()
}

#[tokio::test]
async fn large_file_exact_edit_is_fast() {
    let fx = Fixture::new();
    let src = big_c_file(40_000); // ~1.5 MB, 200k lines
    let path = fx.write("big.c", &src);
    let start = Instant::now();
    edit(&fx, "big.c", "\tint b = a * 39999;", "\tint b = a * -1;")
        .await
        .unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(read(&path), src.replace("a * 39999;", "a * -1;"));
}

/// A miss on a large file runs the whole fuzzy cascade; it must stay bounded.
/// The fuzzy cascade on a miss must stay linear in the file's size: a quadratic replacer would take hours on a big
/// file. Measured as growth (4× the file, the same machine and load, best of three), not as seconds, so a loaded
/// machine slows both sizes alike: linear work grows about 4×, quadratic about 16×.
#[tokio::test]
async fn large_file_miss_is_bounded() {
    let fx = Fixture::new();
    let mut best = [Duration::MAX; 2];
    for _ in 0..3 {
        for (slot, functions) in [(0, 10_000), (1, 40_000)] {
            let name = format!("big{functions}.c");
            let src = big_c_file(functions);
            let path = fx.write(&name, &src);
            let start = Instant::now();
            let err = edit(
                &fx,
                &name,
                "int g(int a) {\n\tint b = a * 7;\n\tint c = b * 2;\n\treturn c;\n}",
                "x",
            )
            .await
            .unwrap_err();
            best[slot] = best[slot].min(start.elapsed());
            assert!(err.to_string().contains("Could not find"), "{err}");
            assert_eq!(read(&path), src);
        }
    }
    let growth = best[1].as_secs_f64() / best[0].as_secs_f64().max(1e-3);
    eprintln!(
        "miss: 10k functions {:?}, 40k {:?}, growth {growth:.1}",
        best[0], best[1]
    );
    assert!(
        growth < 8.0,
        "fuzzy cascade grew {growth:.1}x for 4x the file: {best:?}"
    );
}

#[tokio::test]
async fn non_utf8_source_is_refused_untouched() {
    let fx = Fixture::new();
    let bytes = b"/* caf\xe9 */\nint x;\n".to_vec();
    let path = fx.write("latin1.c", &bytes);
    let err = edit(&fx, "latin1.c", "int x;", "int y;").await.unwrap_err();
    assert!(err.to_string().contains("non-UTF-8"), "{err}");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[tokio::test]
async fn file_without_trailing_newline_and_crlf_new_string() {
    let fx = Fixture::new();
    let path = fx.write("main.go", "package main\nfunc main() {}");
    edit(
        &fx,
        "main.go",
        "func main() {}",
        "func main() {\r\n\tprintln(1)\r\n}",
    )
    .await
    .unwrap();
    assert_eq!(read(&path), "package main\nfunc main() {\n\tprintln(1)\n}");
}

#[tokio::test]
async fn replace_all_with_overlapping_pattern() {
    let fx = Fixture::new();
    let path = fx.write("o.py", "aaaa\n");
    let meta = edit_all(&fx, "o.py", "aa", "b", true).await.unwrap();
    assert_eq!(read(&path), "bb\n");
    assert_eq!(meta["replacements"], 2);
}
