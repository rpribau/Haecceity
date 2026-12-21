mod common;

use common::{Fixture, read};
use hae_protocol::keys;
use hae_tools::ToolError;
use hae_tools::builtin::EditTool;
use serde_json::{Value, json};

async fn edit(fx: &Fixture, file: &str, old: &str, new: &str) -> Result<String, ToolError> {
    edit_args(
        fx,
        json!({"filePath": fx.path(file), "oldString": old, "newString": new}),
    )
    .await
}

async fn edit_args(fx: &Fixture, args: Value) -> Result<String, ToolError> {
    fx.run(&EditTool, args).await.map(|o| o.output)
}

fn failed(result: Result<String, ToolError>) -> String {
    match result {
        Err(ToolError::Failed(msg)) => msg,
        other => panic!("expected Failed, got {other:?}"),
    }
}

#[tokio::test]
async fn edit_exact_replacement_asks_with_diff() {
    let fx = Fixture::new();
    let path = fx.write("src/lib.rs", "fn a() {}\nfn b() {}\n");
    let out = edit(&fx, "src/lib.rs", "fn b() {}", "fn c() {}")
        .await
        .unwrap();
    // A one-line declaration swap (`fn b` → `fn c`) is flagged since T11-002.
    assert_eq!(
        out,
        format!("Edit applied successfully.\n\nThis removed `fn b() {{}}`. {REMOVED}")
    );
    assert_eq!(read(&path), "fn a() {}\nfn c() {}\n");
    let asks = fx.gate.asks();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].permission, keys::EDIT);
    assert_eq!(asks[0].patterns, ["src/lib.rs"]);
    assert_eq!(asks[0].always, ["*"]);
    assert_eq!(asks[0].metadata["filepath"], json!(path));
    let diff = asks[0].metadata["diff"].as_str().unwrap();
    assert!(diff.contains("-fn b() {}\n+fn c() {}"), "{diff}");
}

#[tokio::test]
async fn edit_multiple_matches_error() {
    let fx = Fixture::new();
    let path = fx.write("a.txt", "x = 1\nx = 1\n");
    let msg = failed(edit(&fx, "a.txt", "x = 1", "x = 2").await);
    assert!(
        msg.starts_with("Found multiple matches for oldString."),
        "{msg}"
    );
    assert_eq!(read(&path), "x = 1\nx = 1\n");
    assert!(fx.gate.asks().is_empty());
}

#[tokio::test]
async fn edit_multiple_matches_lists_lines() {
    let fx = Fixture::new();
    fx.write(
        "a.rs",
        "fn a() {\n    x += 1;\n}\nfn b() {\n    x += 1;\n}\n",
    );
    let msg = failed(edit(&fx, "a.rs", "x += 1;", "x += 2;").await);
    assert_eq!(
        msg,
        "Found multiple matches for oldString. It occurs 2 times; extend oldString with 1-2 surrounding lines from the match you mean, so it matches exactly once.\n\n\
         Match at line 2:\n<content>\n1: fn a() {\n2:     x += 1;\n3: }\n4: fn b() {\n</content>\n\n\
         Match at line 5:\n<content>\n3: }\n4: fn b() {\n5:     x += 1;\n6: }\n</content>\n\n\
         Set replaceAll to true only if you really mean every occurrence."
    );
}

#[tokio::test]
async fn edit_multiple_matches_capped() {
    let fx = Fixture::new();
    fx.write("a.txt", "x\n".repeat(11));
    let msg = failed(edit(&fx, "a.txt", "x", "y").await);
    assert!(msg.contains("It occurs 11 times"), "{msg}");
    assert_eq!(msg.matches("Match at line").count(), 8, "{msg}");
    assert!(msg.contains("Match at line 8:"), "{msg}");
    assert!(!msg.contains("Match at line 9:"), "{msg}");
    assert!(msg.contains("...and 3 more."), "{msg}");
    assert!(
        msg.ends_with("only if you really mean every occurrence."),
        "{msg}"
    );
}

#[tokio::test]
async fn edit_replace_all() {
    let fx = Fixture::new();
    let path = fx.write("a.txt", "foo bar foo\nfoo\n");
    let args =
        json!({"filePath": path, "oldString": "foo", "newString": "baz", "replaceAll": true});
    edit_args(&fx, args).await.unwrap();
    assert_eq!(read(&path), "baz bar baz\nbaz\n");
}

#[tokio::test]
async fn edit_preserves_crlf_and_bom() {
    let fx = Fixture::new();
    let path = fx.write("w.txt", "\u{feff}one\r\ntwo\r\nthree\r\n");
    edit(&fx, "w.txt", "one\ntwo", "uno\ndos").await.unwrap();
    assert_eq!(read(&path), "\u{feff}uno\r\ndos\r\nthree\r\n");
    // oldString with CRLF matches too.
    edit(&fx, "w.txt", "dos\r\nthree", "tres").await.unwrap();
    assert_eq!(read(&path), "\u{feff}uno\r\ntres\r\n");
}

#[tokio::test]
async fn edit_curly_quote_fallback() {
    let fx = Fixture::new();
    let path = fx.write("q.py", "print(\u{201c}hi\u{201d})\nx = 1\n");
    edit(&fx, "q.py", "print(\"hi\")", "print('bye')")
        .await
        .unwrap();
    assert_eq!(read(&path), "print('bye')\nx = 1\n");
    // And the other way round: model sends typographic quotes, file has ASCII.
    let path = fx.write("r.py", "say('ok')\n");
    edit(&fx, "r.py", "say(\u{2018}ok\u{2019})", "say('k')")
        .await
        .unwrap();
    assert_eq!(read(&path), "say('k')\n");
}

#[tokio::test]
async fn edit_trailing_whitespace_fallback() {
    let fx = Fixture::new();
    let path = fx.write("t.rs", "fn main() {   \n    run();\t\n}\n");
    edit(&fx, "t.rs", "fn main() {\n    run();\n}", "fn main() {}")
        .await
        .unwrap();
    assert_eq!(read(&path), "fn main() {}\n");
}

#[tokio::test]
async fn edit_empty_old_string() {
    let fx = Fixture::new();
    let created = edit(&fx, "new/file.txt", "", "content\n").await.unwrap();
    assert_eq!(created, "Edit applied successfully.");
    assert_eq!(read(&fx.path("new/file.txt")), "content\n");
    assert_eq!(fx.gate.permissions(), [keys::EDIT]);

    let msg = failed(edit(&fx, "new/file.txt", "", "other").await);
    assert!(
        msg.starts_with("oldString cannot be empty when editing an existing file."),
        "{msg}"
    );
}

#[tokio::test]
async fn edit_misses() {
    let fx = Fixture::new();
    fx.write("m.txt", "alpha\nbeta\n");
    let msg = failed(edit(&fx, "m.txt", "gamma", "delta").await);
    assert!(
        msg.starts_with("Could not find oldString in the file."),
        "{msg}"
    );
    let msg = failed(edit(&fx, "m.txt", "gamma", "beta").await);
    assert!(msg.contains("newString is already in the file"), "{msg}");
    let msg = failed(edit(&fx, "m.txt", "alpha", "alpha").await);
    assert!(msg.starts_with("No changes to apply"), "{msg}");
    let msg = failed(edit(&fx, "missing.txt", "a", "b").await);
    assert_eq!(
        msg,
        format!("File {} not found", fx.path("missing.txt").display())
    );
}

#[tokio::test]
async fn edit_refuses_disproportionate_match() {
    // A 3-line oldString whose anchors enclose a huge middle line: the block-anchor and
    // context-aware replacers would match it, the guard refuses.
    let fx = Fixture::new();
    let original = format!("start\n{}\nend\n", "y".repeat(3000));
    let path = fx.write("d.txt", &original);
    let msg = failed(edit(&fx, "d.txt", "start\n\nend", "x").await);
    assert!(
        msg.starts_with("Refusing replacement because the matched span is much larger"),
        "{msg}"
    );
    assert_eq!(read(&path), original);
}

#[tokio::test]
async fn edit_rejected_by_user() {
    let fx = Fixture::new();
    let path = fx.write("a.txt", "a\n");
    fx.gate.reject.lock().unwrap().push(keys::EDIT.into());
    let err = edit(&fx, "a.txt", "a", "b").await.unwrap_err();
    assert_eq!(err, ToolError::Rejected { feedback: None });
    assert_eq!(read(&path), "a\n");
}

#[tokio::test]
async fn fuzzy_edit_reindents_nested_python_block() {
    let fx = Fixture::new();
    let path = fx.write(
        "parser.py",
        "class Parser:\n    def run(self):\n        if self.ready:\n            step()\n        return 0\n",
    );
    // oldString starts mid-line and has an 11-space indent: only line_trimmed matches
    edit(
        &fx,
        "parser.py",
        "if self.ready:\n           step()",
        "if not self.ready:\n            raise RuntimeError()",
    )
    .await
    .unwrap();
    assert_eq!(
        read(&path),
        "class Parser:\n    def run(self):\n        if not self.ready:\n            raise RuntimeError()\n        return 0\n"
    );
}

#[tokio::test]
async fn fuzzy_edit_reindents_tab_indented_go_block() {
    let fx = Fixture::new();
    let path = fx.write(
        "run.go",
        "func run(ready bool) int {\n\tif ready {\n\t\tstep()\n\t}\n\treturn 0\n}\n",
    );
    edit(
        &fx,
        "run.go",
        "if ready {\n        step()",
        "if !ready {\n\n\t\treturn -1",
    )
    .await
    .unwrap();
    // the blank line stays blank; the already-tabbed line is not indented twice
    assert_eq!(
        read(&path),
        "func run(ready bool) int {\n\tif !ready {\n\n\t\treturn -1\n\t}\n\treturn 0\n}\n"
    );
}

#[tokio::test]
async fn fuzzy_edit_keeps_newstring_that_is_already_indented() {
    let fx = Fixture::new();
    let path = fx.write(
        "parser.py",
        "def run(self):\n    if self.ready:\n        step()\n",
    );
    edit(
        &fx,
        "parser.py",
        "if self.ready:\n       step()",
        "    if not self.ready:\n        raise RuntimeError()",
    )
    .await
    .unwrap();
    assert_eq!(
        read(&path),
        "def run(self):\n    if not self.ready:\n        raise RuntimeError()\n"
    );
}

#[tokio::test]
async fn edit_description_quotes_real_errors() {
    use hae_tools::Tool;
    let description = EditTool.definition().description;
    let quoted: Vec<&str> = description
        .split("with an error \"")
        .skip(1)
        .map(|rest| &rest[..rest.find('"').unwrap()])
        .collect();
    assert_eq!(quoted.len(), 2, "{description}");

    let fx = Fixture::new();
    fx.write("a.txt", "x\nx\n");
    let produced = [
        failed(edit(&fx, "a.txt", "missing", "y").await),
        failed(edit(&fx, "a.txt", "x", "y").await),
    ];
    // The multiple-matches error goes on to list the matches; the description quotes its opening.
    for error in quoted {
        assert!(
            produced.iter().any(|p| p.starts_with(error)),
            "not produced: {error}"
        );
    }
}

#[tokio::test]
async fn edit_miss_shows_closest_block() {
    let fx = Fixture::new();
    let lines: Vec<String> = (1..=30).map(|i| format!("let v{i} = {i};")).collect();
    let body = format!("fn main() {{\n{}\n    total(a, b)\n}}\n", lines.join("\n"));
    fx.write("m.rs", &body);
    let msg = failed(edit(&fx, "m.rs", "    total(a, c)\n}", "x").await);
    assert!(
        msg.starts_with("Could not find oldString in the file."),
        "{msg}"
    );
    assert!(
        msg.contains(
            "The file changed since you read it (or oldString is not exact). \
             Lines 32-33 now read:\n<content>\n32:     total(a, b)\n33: }\n</content>"
        ),
        "{msg}"
    );

    // Nothing similar: the plain message, no block.
    let msg = failed(edit(&fx, "m.rs", "class Square:\n    pass", "x").await);
    assert_eq!(
        msg,
        "Could not find oldString in the file. It must match exactly, including whitespace, indentation, and line endings."
    );
}

const REMOVED: &str = "If you meant to add code, undo it: call edit with oldString = the newString you just sent, and newString = your original oldString followed by the new code.";

#[tokio::test]
async fn edit_warns_on_replace_instead_of_insert() {
    let fx = Fixture::new();
    fx.write(
        "m.cpp",
        "bool Matrix::operator==(const Matrix& o) const {\n    return data == o.data;\n}\n",
    );
    let out = edit(
        &fx,
        "m.cpp",
        "bool Matrix::operator==(const Matrix& o) const {\n    return data == o.data;\n}",
        "Matrix Matrix::transpose() const {\n    Matrix t(cols, rows);\n    for (int i = 0; i < rows; ++i)\n        for (int j = 0; j < cols; ++j)\n            t.at(j, i) = at(i, j);\n    return t;\n}",
    )
    .await
    .unwrap();
    assert_eq!(
        out,
        format!(
            "Edit applied successfully.\n\nThis removed `bool Matrix::operator==(const Matrix& o) const {{`. {REMOVED}"
        )
    );

    fx.write(
        "s.h",
        "/* Uppercase ASCII letters of s in place. */\nvoid str_upper(char *s);\n",
    );
    let out = edit(
        &fx,
        "s.h",
        "/* Uppercase ASCII letters of s in place. */\nvoid str_upper(char *s);",
        "/* Count words in string s, split on whitespace. */\nsize_t count_words(const char *s);",
    )
    .await
    .unwrap();
    // The warning quotes the declaration that was lost, not the comment above it.
    assert!(
        out.ends_with(&format!(
            "This removed `void str_upper(char *s);`. {REMOVED}"
        )),
        "{out}"
    );

    // T9-001 false negative: `def perimeter(self):` survives, the class declaration does not.
    let square = "class Square:\n    def __init__(self, side):\n        self.side = side\n\n    def area(self):\n        return self.side ** 2\n\n    def perimeter(self):\n        return 4 * self.side\n";
    fx.write("shapes.py", square);
    let out = edit(
        &fx,
        "shapes.py",
        square,
        "class Rectangle:\n    def __init__(self, width, height):\n        self.width = width\n        self.height = height\n\n    def area(self):\n        return self.width * self.height\n\n    def perimeter(self):\n        return 2 * (self.width + self.height)\n",
    )
    .await
    .unwrap();
    assert_eq!(
        out,
        format!("Edit applied successfully.\n\nThis removed `class Square:`. {REMOVED}")
    );

    // A one-line declaration swap warns too (T11-002), though the new line is shorter.
    fx.write("o.hpp", "    bool operator==(const Matrix& other) const;\n");
    let out = edit(
        &fx,
        "o.hpp",
        "    bool operator==(const Matrix& other) const;",
        "    Matrix transpose() const; // returns the transposed matrix",
    )
    .await
    .unwrap();
    assert_eq!(
        out,
        format!(
            "Edit applied successfully.\n\nThis removed `bool operator==(const Matrix& other) const;`. {REMOVED}"
        )
    );

    fx.write(
        "m.hpp",
        "struct Matrix {\n    bool operator==(const Matrix& other) const;\n};\n",
    );
    // Anchor kept in both strings: an insert, no warning.
    let out = edit(&fx, "m.hpp", "};\n", "};\n\nint size();\n")
        .await
        .unwrap();
    assert_eq!(out, "Edit applied successfully.");
    // `size` renamed to `n`: a declaration swap, so it warns.
    let out = edit(&fx, "m.hpp", "int size();", "int n();").await.unwrap();
    assert_eq!(
        out,
        format!("Edit applied successfully.\n\nThis removed `int size();`. {REMOVED}")
    );
}

/// T11-002 missed: `pub fn mean` → `pub fn median`. The two signatures are 0.95 similar, so the
/// old line-similarity test read it as a rename.
#[tokio::test]
async fn edit_warns_when_function_is_renamed_by_replace() {
    let fx = Fixture::new();
    let stats = "pub fn mean(xs: &[f64]) -> Option<f64> {\n    if xs.is_empty() {\n        return None;\n    }\n    Some(xs.iter().sum::<f64>() / xs.len() as f64)\n}\n";
    let path = fx.write("stats.rs", stats);
    let out = edit(
        &fx,
        "stats.rs",
        stats.trim_end(),
        "pub fn median(xs: &[f64]) -> Option<f64> {\n    if xs.is_empty() {\n        return None;\n    }\n    let mut v = xs.to_vec();\n    v.sort_by(|a, b| a.total_cmp(b));\n    Some(v[v.len() / 2])\n}",
    )
    .await
    .unwrap();
    assert_eq!(
        out,
        format!(
            "Edit applied successfully.\n\nThis removed `pub fn mean(xs: &[f64]) -> Option<f64> {{`. {REMOVED}"
        )
    );
    assert!(read(&path).starts_with("pub fn median("));
}

/// T11-002 missed: one-line declaration swaps, a C++ method and a C header guard.
#[tokio::test]
async fn edit_warns_on_one_line_declaration_swaps() {
    let fx = Fixture::new();
    fx.write(
        "matrix.hpp",
        "class Matrix {\n    bool operator==(const Matrix& other) const;\n};\n",
    );
    let out = edit(
        &fx,
        "matrix.hpp",
        "    bool operator==(const Matrix& other) const;",
        "    Matrix transpose() const;",
    )
    .await
    .unwrap();
    assert_eq!(
        out,
        format!(
            "Edit applied successfully.\n\nThis removed `bool operator==(const Matrix& other) const;`. {REMOVED}"
        )
    );

    fx.write(
        "strutil.h",
        "#ifndef STRUTIL_H\n#define STRUTIL_H\n\n#endif\n",
    );
    let out = edit(
        &fx,
        "strutil.h",
        "#ifndef STRUTIL_H",
        "size_t count_words(const char *s);",
    )
    .await
    .unwrap();
    assert_eq!(
        out,
        format!("Edit applied successfully.\n\nThis removed `#ifndef STRUTIL_H`. {REMOVED}")
    );
}

/// T11-002 false positives: a line extended in place, and a body fix that keeps its declaration.
#[tokio::test]
async fn edit_does_not_warn_on_extended_lines_or_kept_names() {
    let fx = Fixture::new();
    let path = fx.write("shapes.py", "from shapes import Circle, Square\n");
    let out = edit(
        &fx,
        "shapes.py",
        "from shapes import Circle, Square",
        "from shapes import Circle, Square, Rectangle",
    )
    .await
    .unwrap();
    assert_eq!(out, "Edit applied successfully.");
    assert_eq!(
        read(&path),
        "from shapes import Circle, Square, Rectangle\n"
    );

    // The slugify body rewrites (bolt1 and bolt2 py-fix): `def slugify` is kept.
    let path = fx.write("slug.py", "def slugify(text):\n    return text.lower()\n");
    let out = edit(
        &fx,
        "slug.py",
        "def slugify(text):\n    return text.lower()",
        "def slugify(text):\n    text = text.strip().lower()\n    return re.sub(r'[^a-z0-9]+', '-', text).strip('-')",
    )
    .await
    .unwrap();
    assert_eq!(out, "Edit applied successfully.");
    assert!(read(&path).contains("re.sub("));
}

/// A call or assignment is not a declaration, so replacing it never warns, even when the name changes.
#[tokio::test]
async fn edit_does_not_warn_on_calls_without_a_declaration() {
    let fx = Fixture::new();
    let path = fx.write("report.py", "def report(xs):\n    return mean(xs)\n");
    let out = edit(
        &fx,
        "report.py",
        "    return mean(xs)",
        "    return median(xs)",
    )
    .await
    .unwrap();
    assert_eq!(out, "Edit applied successfully.");
    assert_eq!(read(&path), "def report(xs):\n    return median(xs)\n");
}

/// T9-001 false positives: correct one-line fixes from tuning2 got the warning.
#[tokio::test]
async fn edit_does_not_warn_on_one_line_fixes() {
    let fx = Fixture::new();
    for (file, old, new) in [
        ("a.c", "    return sum / n;", "    return (double)sum / n;"),
        (
            "r.cpp",
            "        head_ = head_ + 1;",
            "        head_ = (head_ + 1) % N;",
        ),
        (
            "t.rs",
            "    let mut total = 0;",
            "    let mut total: i32 = 0;",
        ),
    ] {
        let path = fx.write(file, format!("{{\n{old}\n}}\n"));
        let out = edit(&fx, file, old, new).await.unwrap();
        assert_eq!(out, "Edit applied successfully.", "{file}");
        assert_eq!(read(&path), format!("{{\n{new}\n}}\n"));
    }
    // Multi-line, signature kept: a body fix, no warning.
    let path = fx.write("f.py", "def mean(xs):\n    return sum(xs) // len(xs)\n");
    let out = edit(
        &fx,
        "f.py",
        "def mean(xs):\n    return sum(xs) // len(xs)",
        "def mean(xs):\n    return sum(xs) / len(xs)",
    )
    .await
    .unwrap();
    assert_eq!(out, "Edit applied successfully.");
    assert_eq!(read(&path), "def mean(xs):\n    return sum(xs) / len(xs)\n");
}

/// Tuning2: oldString copied from `read` output with its `N: ` prefixes; all 15 missed.
#[tokio::test]
async fn edit_strips_read_line_number_prefixes() {
    let fx = Fixture::new();
    let path = fx.write("m.py", "def f():\n\n    return 1\n");
    let out = edit(
        &fx,
        "m.py",
        "1: def f():\n2:\n3:     return 1",
        "1: def f():\n2: \n3:     return 2",
    )
    .await
    .unwrap();
    assert_eq!(out, "Edit applied successfully.");
    assert_eq!(read(&path), "def f():\n\n    return 2\n");

    // Only oldString carries them: newString is written as is.
    edit(&fx, "m.py", "3:     return 2", "    return 3")
        .await
        .unwrap();
    assert_eq!(read(&path), "def f():\n\n    return 3\n");

    // A file whose lines really start with `N: ` is matched as written.
    let path = fx.write("list.txt", "1: a\n2: b\n");
    edit(&fx, "list.txt", "2: b", "2: c").await.unwrap();
    assert_eq!(read(&path), "1: a\n2: c\n");

    // Not every line prefixed: no stripping, a normal miss.
    let msg = failed(edit(&fx, "m.py", "1: def f():\n    return 3", "x").await);
    assert!(msg.starts_with("Could not find oldString"), "{msg}");
}

#[tokio::test]
async fn batch_applies_edits_in_order_with_one_ask() {
    let fx = Fixture::new();
    let path = fx.write("a.rs", "fn a() {}\nfn b() {}\nfn c() {}\n");
    let out = edit_args(
        &fx,
        json!({"filePath": path, "edits": [
            {"oldString": "fn a() {}", "newString": "fn a() { 1 }"},
            {"oldString": "fn b() {}", "newString": "fn b() { 2 }"},
            {"oldString": "fn c() {}", "newString": "fn c() { 3 }"},
        ]}),
    )
    .await
    .unwrap();
    assert_eq!(out, "Applied 3 edits successfully.");
    assert_eq!(read(&path), "fn a() { 1 }\nfn b() { 2 }\nfn c() { 3 }\n");
    let asks = fx.gate.asks();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].permission, keys::EDIT);
    assert_eq!(asks[0].patterns, ["a.rs"]);
    let diff = asks[0].metadata["diff"].as_str().unwrap();
    assert!(
        diff.contains("+fn a() { 1 }") && diff.contains("+fn c() { 3 }"),
        "{diff}"
    );
}

#[tokio::test]
async fn batch_edit_sees_the_result_of_the_previous_one() {
    let fx = Fixture::new();
    let path = fx.write("a.txt", "one\n");
    edit_args(
        &fx,
        json!({"filePath": path, "edits": [
            {"oldString": "one", "newString": "two"},
            {"oldString": "two", "newString": "two\nthree"},
        ]}),
    )
    .await
    .unwrap();
    assert_eq!(read(&path), "two\nthree\n");
}

#[tokio::test]
async fn batch_failure_leaves_file_untouched_and_names_index() {
    let fx = Fixture::new();
    let original = "x = 1\ny = 2\ny = 2\n";
    let path = fx.write("a.txt", original);
    let msg = failed(
        edit_args(
            &fx,
            json!({"filePath": path, "edits": [
                {"oldString": "x = 1", "newString": "x = 9"},
                {"oldString": "y = 2", "newString": "y = 3"},
                {"oldString": "nope", "newString": "z"},
            ]}),
        )
        .await,
    );
    assert!(
        msg.starts_with(
            "edits[1] failed, so none of the 3 edits were applied and the file is unchanged.\n\n\
             Found multiple matches for oldString. It occurs 2 times;"
        ),
        "{msg}"
    );
    assert!(msg.contains("Match at line 3:"), "{msg}");
    assert_eq!(read(&path), original);
    assert!(fx.gate.asks().is_empty());

    // A miss in a batch gets the single form's closest-block hint.
    let msg = failed(
        edit_args(
            &fx,
            json!({"filePath": path, "edits": [
                {"oldString": "x = 1", "newString": "x = 9"},
                {"oldString": "x = 1\ny = 2\n", "newString": "w"},
            ]}),
        )
        .await,
    );
    assert!(msg.starts_with("edits[1] failed"), "{msg}");
    assert!(
        msg.contains("Could not find oldString") && msg.contains("1: x = 9"),
        "{msg}"
    );
    assert_eq!(read(&path), original);
}

#[tokio::test]
async fn batch_rejects_both_forms_and_empty_list() {
    let fx = Fixture::new();
    let path = fx.write("a.txt", "a\n");
    let msg = failed(
        edit_args(
            &fx,
            json!({"filePath": path, "oldString": "a", "newString": "b",
                   "edits": [{"oldString": "a", "newString": "c"}]}),
        )
        .await,
    );
    assert_eq!(
        msg,
        "Use one form: either oldString/newString or edits, not both."
    );
    let msg = failed(edit_args(&fx, json!({"filePath": path, "edits": []})).await);
    assert!(msg.starts_with("edits is empty"), "{msg}");
    let msg = failed(edit_args(&fx, json!({"filePath": path})).await);
    assert!(
        msg.starts_with("oldString and newString are required"),
        "{msg}"
    );
    assert_eq!(read(&path), "a\n");
}

#[tokio::test]
async fn batch_coerces_string_booleans_and_warns_per_edit() {
    let fx = Fixture::new();
    let path = fx.write("a.rs", "fn a() {}\nlet x = 1;\nlet x = 1;\n");
    let args = hae_tools::ToolRegistry::with_builtins()
        .parse_arguments(
            "edit",
            &json!({"filePath": path, "edits": [
                {"oldString": "x = 1", "newString": "x = 2", "replaceAll": "true"},
                {"oldString": "fn a() {}", "newString": "fn b() {}"},
            ]})
            .to_string(),
        )
        .unwrap();
    let out = edit_args(&fx, args).await.unwrap();
    assert_eq!(
        out,
        format!("Applied 2 edits successfully.\n\nedits[1]: This removed `fn a() {{}}`. {REMOVED}")
    );
    assert_eq!(read(&path), "fn b() {}\nlet x = 2;\nlet x = 2;\n");
}

#[tokio::test]
async fn multiple_matches_with_identical_windows_show_distinguishing_lines() {
    let fx = Fixture::new();
    let arms = "    match c {\n        'a' => 1,\n        'b' => 2,\n        _ => 0,\n    }\n}\n";
    fx.write(
        "s.rs",
        format!("fn symbol(c: char) -> u8 {{\n{arms}\nfn ascii_symbol(c: char) -> u8 {{\n{arms}"),
    );
    let msg = failed(edit(&fx, "s.rs", "        _ => 0,", "        _ => 9,").await);
    assert_eq!(
        msg,
        "Found multiple matches for oldString. It occurs 2 times; include a line that differs between the matches, such as the first line shown for each, and every line from it down to the match, so it matches exactly once.\n\n\
         Match at line 5:\n<content>\n1: fn symbol(c: char) -> u8 {\n...\n3:         'a' => 1,\n4:         'b' => 2,\n5:         _ => 0,\n6:     }\n7: }\n</content>\n\n\
         Match at line 13:\n<content>\n9: fn ascii_symbol(c: char) -> u8 {\n...\n11:         'a' => 1,\n12:         'b' => 2,\n13:         _ => 0,\n14:     }\n15: }\n</content>\n\n\
         Set replaceAll to true only if you really mean every occurrence."
    );
}
