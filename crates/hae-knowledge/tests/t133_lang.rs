//! T133 (SEC-B, docs/design/V0.3.2-PART-B.md §10.5): a hostile source file in Java, Kotlin, Ruby or
//! PHP against the parser's deadline (LG1). `lang2.rs::hostile_files` has deep brackets, chains and
//! huge build files; these are the shapes the four grammars' own scanners (C code that keeps a stack
//! between tokens) handle: string interpolation inside strings, heredocs that never end, many
//! heredocs opened on one line, raw strings, text blocks, percent literals, and a Kotlin file of one-line
//! errors (the second parse of LG1's deviation 2). Each file must end as at least a file node, in time,
//! without bringing the process down.

use hae_knowledge::*;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const DEEP: usize = 40_000;

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, text).unwrap();
}

fn hostile() -> Vec<(String, String)> {
    let n = DEEP;
    let mut files: Vec<(String, String)> = Vec::new();
    let mut add = |name: &str, text: String| files.push((name.to_owned(), text));
    // Ruby: strings inside interpolations inside strings, heredocs that never end, a line that
    // opens thousands of heredocs, nested percent literals, a regexp with interpolation.
    add(
        "deep_interp.rb",
        format!("x = {}1{}\n", "\"#{".repeat(n), "}\"".repeat(n)),
    );
    add(
        "heredocs.rb",
        (0..n).map(|i| format!("a{i} = <<~E{i}\n")).collect(),
    );
    add(
        "one_line.rb",
        format!(
            "f({})\n",
            (0..n / 4)
                .map(|i| format!("<<H{i}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    );
    add(
        "percent.rb",
        format!(
            "x = {}y{}\n",
            "%w[%q(%r{".repeat(n / 3),
            "}])".repeat(n / 3)
        ),
    );
    add(
        "regexp.rb",
        format!("x = /{}a{}/\n", "#{/".repeat(n), "/}".repeat(n)),
    );
    // PHP: heredocs and nowdocs that never end, interpolation inside interpolation, a file that
    // goes in and out of PHP.
    add(
        "heredocs.php",
        format!(
            "<?php\n{}",
            (0..n)
                .map(|i| format!("$a = <<<E{i}\n{{$b[<<<'N{i}'\n"))
                .collect::<String>()
        ),
    );
    add(
        "deep_interp.php",
        format!(
            "<?php $x = \"{}1{}\";\n",
            "{$a[\"".repeat(n),
            "\"]}".repeat(n)
        ),
    );
    add("in_and_out.php", "<?php ?>x<?= ?>".repeat(n));
    // Kotlin: string templates inside templates, an unended raw string, and one-line bodies that
    // the grammar takes for errors, so the file is parsed twice.
    add(
        "deep_template.kt",
        format!("val x = {}1{}\n", "\"${".repeat(n), "}\"".repeat(n)),
    );
    add(
        "raw.kt",
        format!("val x = \"\"\"{}\n", "${\"\"\"".repeat(n)),
    );
    add(
        "errors.kt",
        (0..n / 4)
            .map(|i| format!("interface A{i} {{ fun b() }} object O{i} {{ fun c() {{}} }}\n"))
            .collect(),
    );
    // Java: unended text blocks, Unicode escapes that end lines, generics and annotations nested.
    add(
        "text_blocks.java",
        format!(
            "class A {{ String s = {}",
            "\"\"\"\n\\u0022\\u0022\\u0022".repeat(n / 2)
        ),
    );
    add(
        "generics.java",
        format!("class A {{ {}X{} f; }}\n", "List<".repeat(n), ">".repeat(n)),
    );
    add(
        "annotations.java",
        format!("{}class A {{}}\n", "@A(@A(".repeat(n / 2)),
    );
    files
}

#[test]
fn t133_hostile_literals_in_the_four_languages_end_in_time() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("p");
    std::fs::create_dir_all(&root).unwrap();
    let files = hostile();
    for (name, text) in &files {
        write(&root, name, text);
    }
    let root = root.canonicalize().unwrap();
    let cfg = ExtractConfig {
        root: root.clone(),
        languages: vec![
            Language::Java,
            Language::Kotlin,
            Language::Ruby,
            Language::Php,
        ],
        exclude: Vec::new(),
        max_files: 1_000,
        max_file_bytes: 16 * 1024 * 1024,
        git: false,
        secrets: Vec::new(),
    };
    let start = Instant::now();
    let batch = extract_project(&cfg, &[]).unwrap();
    let took = start.elapsed();
    // `hostile_files` has the same bound for twice as many files, in a debug build beside others.
    assert!(took < Duration::from_secs(90), "{took:?}");
    for (name, _) in &files {
        let key = format!("file:{name}");
        assert!(batch.nodes.iter().any(|n| n.key == key), "{key}");
    }
}
