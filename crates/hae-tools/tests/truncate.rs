use hae_tools::{Capture, OutputLimits, TruncateDirection, truncate_output};

fn spill_file(output: &str) -> std::path::PathBuf {
    let marker = "Full output saved to: ";
    let start = output.find(marker).unwrap() + marker.len();
    output[start..].lines().next().unwrap().into()
}

#[test]
fn truncate_unchanged_under_limits() {
    let dir = tempfile::tempdir().unwrap();
    let spill = dir.path().join("spill");
    let text = "a\nb\nc";
    let out = truncate_output(
        text,
        &OutputLimits::default(),
        TruncateDirection::Head,
        &spill,
    )
    .unwrap();
    assert_eq!(out, text);
    assert!(!spill.exists());
}

#[test]
fn truncate_head_by_lines() {
    let dir = tempfile::tempdir().unwrap();
    let spill = dir.path().join("spill");
    let text: String = (1..=10).map(|i| format!("line{i}\n")).collect();
    let limits = OutputLimits {
        max_lines: 3,
        max_bytes: 1024,
    };
    let out = truncate_output(&text, &limits, TruncateDirection::Head, &spill).unwrap();
    let file = spill_file(&out);
    assert_eq!(
        out,
        format!(
            "line1\nline2\nline3\n\n...8 lines truncated...\n\n\
             The tool call succeeded but the output was truncated. Full output saved to: {}\n\
             Use Grep to search the full content or Read with offset/limit to view specific sections.",
            file.display()
        )
    );
    assert!(file.starts_with(&spill));
    assert_eq!(std::fs::read_to_string(file).unwrap(), text);
}

#[test]
fn truncate_tail_by_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let text: String = (1..=100).map(|i| format!("{i:04}\n")).collect::<String>() + "end";
    let limits = OutputLimits {
        max_lines: 1000,
        max_bytes: 14,
    };
    let out = truncate_output(&text, &limits, TruncateDirection::Tail, dir.path()).unwrap();
    // Kept: "0099\n0100\nend" = 13 bytes.
    assert!(
        out.starts_with(&format!("...{} bytes truncated...\n\n", text.len() - 13)),
        "{out}"
    );
    assert!(out.ends_with("\n\n0099\n0100\nend"), "{out}");
    assert!(out.contains("The tool call succeeded but the output was truncated."));
    assert_eq!(std::fs::read_to_string(spill_file(&out)).unwrap(), text);
}

/// `output` with the spill path taken out, so two spills of one text compare equal.
fn without_spill(output: &str) -> String {
    if !output.contains("Full output saved to: ") {
        return output.to_string();
    }
    output.replace(&spill_file(output).display().to_string(), "<spill>")
}

/// T21-001: a capture fed in pieces gives what `truncate_output(Tail)` gives for the whole text.
#[test]
fn capture_matches_truncate_output_for_any_chunking() {
    let dir = tempfile::tempdir().unwrap();
    let texts = [
        (1..=10).map(|i| format!("line{i}\n")).collect::<String>(),
        "one long line without any newline at all, longer than the cap".to_string(),
        "a\nb\n\n\nc".to_string(),
        (1..=300)
            .map(|i| format!("{i:x}-{}\n", "é".repeat(i % 7)))
            .collect::<String>(),
    ];
    let limits = [
        OutputLimits {
            max_lines: 3,
            max_bytes: 1024,
        },
        OutputLimits {
            max_lines: 1000,
            max_bytes: 40,
        },
        OutputLimits {
            max_lines: 5,
            max_bytes: 60,
        },
    ];
    for text in &texts {
        for limit in &limits {
            let expected = truncate_output(
                text,
                limit,
                TruncateDirection::Tail,
                &dir.path().join("whole"),
            )
            .unwrap();
            for chunk in [1, 7, 4096] {
                let mut capture = Capture::new(limit, &dir.path().join("capture"));
                for piece in text.as_bytes().chunks(chunk) {
                    capture.push(piece);
                }
                let got = capture.finish(30_000).unwrap();
                assert_eq!(
                    without_spill(&got.text),
                    without_spill(&expected),
                    "limit {limit:?}, chunk {chunk}"
                );
                assert_eq!(got.truncated, expected != *text, "limit {limit:?}");
                assert_eq!(got.preview, text.chars().take(30_000).collect::<String>());
            }
        }
    }
}

/// T21-001: however much a command prints, the capture holds at most the byte limit and one chunk,
/// and the spill file has all of it.
#[test]
fn capture_holds_a_bounded_amount_however_much_is_printed() {
    let dir = tempfile::tempdir().unwrap();
    let limits = OutputLimits::default();
    let mut capture = Capture::new(&limits, &dir.path().join("spill"));
    let line = format!("{}\n", "x".repeat(99));
    let chunk = line.repeat(82);
    let mut total = 0;
    let mut most_held = 0;
    while total < 16 * 1024 * 1024 {
        capture.push(chunk.as_bytes());
        total += chunk.len();
        most_held = most_held.max(capture.held());
    }
    assert!(
        most_held <= limits.max_bytes + chunk.len(),
        "held {most_held}"
    );
    let got = capture.finish(30_000).unwrap();
    assert!(got.truncated);
    assert!(got.text.starts_with("..."), "{}", &got.text[..80]);
    assert!(
        got.text.ends_with(&line),
        "{}",
        &got.text[got.text.len() - 80..]
    );
    assert_eq!(got.preview.chars().count(), 30_000);
    assert!(got.preview.starts_with(&line));
    let file = spill_file(&got.text);
    assert_eq!(std::fs::metadata(&file).unwrap().len() as usize, total);
}

/// T64-002: a saved output (both ways of saving) is `0600` in a `0700` session folder under a
/// `0700` root, new or already there with the modes of an older build.
#[cfg(unix)]
#[test]
fn saved_outputs_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("tool-output");
    let session = root.join("ses_1");
    std::fs::create_dir_all(&session).unwrap();
    for d in [&root, &session] {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let limits = OutputLimits {
        max_lines: 3,
        max_bytes: 1024,
    };
    let text: String = (1..=10).map(|i| format!("line{i}\n")).collect();
    let out = truncate_output(&text, &limits, TruncateDirection::Head, &session).unwrap();
    let mut capture = Capture::new(&limits, &session);
    for _ in 0..10 {
        capture.push(b"a line\n");
    }
    let captured = capture.finish(10).unwrap();
    assert!(captured.truncated);
    assert_eq!((mode(&root), mode(&session)), (0o700, 0o700));
    let files: Vec<_> = std::fs::read_dir(&session).unwrap().flatten().collect();
    assert_eq!(files.len(), 2, "{out}");
    for f in files {
        assert_eq!(mode(&f.path()), 0o600, "{:?}", f.path());
    }
}
