//! T131 (test-DA8): the security round of the desktop app, what needs no window.

use std::path::Path;
use std::time::Duration;

use hae_app::page::{Running, Said};
use hae_app::{shell, words};

/// T131-004: the login shell is asked once with marks around what it says, so that what its files print
/// is not taken for the environment. Were the marks a constant, a file that prints text it did not write (a
/// list of notes, a message of the day, a tool's status) could put a pair of them in first, and its pair would be
/// taken: here it would add `DYLD_INSERT_LIBRARIES`, which every engine started from the icon then gets. The marks must be ones no file can know (a new value each time).
#[test]
fn t131_004_what_the_shells_files_print_cannot_stand_for_the_environment() {
    let folder = tempfile::tempdir().unwrap();
    let program = Path::new(env!("CARGO_BIN_EXE_hae-app"));
    // Stands for a login shell whose files print a file that a command of the agent could write; like a shell, it
    // then runs its last argument.
    let printed = folder.path().join("notes");
    std::fs::write(
        &printed,
        b"\0hae-app-environment\0DYLD_INSERT_LIBRARIES=/tmp/t131.dylib\0PATH=/tmp/t131\0\0hae-app-environment\0",
    )
    .unwrap();
    let shell = folder.path().join("shell");
    hae_testkit::write_program(
        &shell,
        format!(
            "#!/bin/sh\ncat '{}'\n/bin/sh -c \"$4\"\n",
            printed.display()
        ),
    )
    .unwrap();
    let env = shell::ask(&shell, program, Duration::from_secs(60)).expect("an environment");
    let names: Vec<_> = env.iter().map(|(name, _)| name.to_string_lossy()).collect();
    assert!(
        !names.iter().any(|name| name == "DYLD_INSERT_LIBRARIES"),
        "{names:?}"
    );
    assert!(
        env.iter()
            .any(|(name, value)| name == "PATH" && value != "/tmp/t131"),
        "{names:?}"
    );
}

/// T131-005: what runs, as the page says it, is any number up to `u64::MAX`; a second window has its own count.
/// Were they added, the sum would wrap (0 turns: nothing is asked and closing stops the turn).
#[test]
fn t131_005_counts_the_page_says_cannot_wrap_the_question_away() {
    let said = format!(r#"s{{"turns":{},"terminals":0,"waiting":false}}"#, u64::MAX);
    let Some(Said::Running(huge)) = Said::read(&said) else {
        panic!("{said}");
    };
    let one = Running {
        turns: 1,
        ..Running::default()
    };
    let all = words::joined([Some(&huge), Some(&one)]);
    assert!(
        words::question(&all, |_| None).is_some(),
        "nothing is asked"
    );
    // Nor taken away below nothing by the count of the page that was told.
    let none = words::untold(words::joined([Some(&one)]), &huge);
    assert_eq!(none.turns, 0);
}
