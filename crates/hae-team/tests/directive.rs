//! Directives (docs/design/KNOWLEDGE-CORE-2.md §8.3; audit F18, F19): the file as §8.3 writes it,
//! render ↔ parse, the caps, the window. Verification at sync is in `store.rs`.

use hae_team::directive::*;

const DESIGN_EXAMPLE: &str = "---
id: 019b2c4e-5a00-7000-8000-000000000001                        # UUID v7 (audit F18)
title: Use the shared error type for every new crate     # ≤ 80
author: acct:github.com/lead
created: 2023-11-14T22:13:20Z
valid_from: 2026-12-18           # date; optional valid_to
applies_to: [repo:github.com/acme/billing, concept:error-model]   # or [team]
priority: normal                 # normal | important
supersedes: 019b2c4e-0000-7000-8000-000000000000                   # optional
---
Every new crate returns `acme_core::Error`; map external errors at the boundary. Rationale: three crates had three
error enums last sprint. Open the concept `error-model` for the mapping table.
";

#[test]
fn the_design_example_parses() {
    let d = parse(DESIGN_EXAMPLE).unwrap();
    assert_eq!(
        d.front.title,
        "Use the shared error type for every new crate"
    );
    assert_eq!(
        d.front.applies_to,
        ["repo:github.com/acme/billing", "concept:error-model"]
    );
    assert_eq!(d.front.priority, Priority::Normal);
    assert_eq!(
        d.front.supersedes.as_deref(),
        Some("019b2c4e-0000-7000-8000-000000000000")
    );
    assert!(d.body.starts_with("Every new crate"));
    assert_eq!(created_at(&d.front), Some(1_700_000_000));
    // render → parse is the identity.
    assert_eq!(parse(&render(&d)).unwrap(), d);
}

#[test]
fn shape_and_caps_are_refused() {
    let base = parse(DESIGN_EXAMPLE).unwrap();
    let with = |f: &dyn Fn(&mut Directive)| {
        let mut d = base.clone();
        f(&mut d);
        parse(&render(&d))
    };
    assert!(with(&|d| d.front.title = "x".repeat(TITLE_MAX + 1)).is_err());
    assert!(with(&|d| d.body = "x".repeat(BODY_MAX + 1)).is_err());
    assert!(with(&|d| d.front.applies_to = vec![]).is_err());
    assert!(with(&|d| d.front.applies_to = vec!["everyone".into()]).is_err());
    assert!(with(&|d| d.front.created = "yesterday".into()).is_err());
    assert!(with(&|d| d.front.valid_from = "18/12/2026".into()).is_err());
    assert!(with(&|d| d.front.id = "../x".into()).is_err());
    assert!(with(&|d| d.front.title = "x".repeat(TITLE_MAX)).is_ok());
    assert!(parse("no frontmatter").is_err());
    assert!(parse("---\nid: 1\n").is_err());
    assert!(parse(&DESIGN_EXAMPLE.replace("priority: normal", "priority: urgent")).is_err());
    // An unknown key from a newer writer is ignored.
    assert!(
        parse(&DESIGN_EXAMPLE.replace("priority: normal", "priority: normal\ncolour: red")).is_ok()
    );
}

#[test]
fn the_window() {
    let mut d = parse(DESIGN_EXAMPLE).unwrap();
    let day = |s: &str| {
        chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp() as u64
    };
    assert!(!live_at(&d.front, day("2026-12-17")));
    assert!(live_at(&d.front, day("2026-12-18")));
    d.front.valid_to = Some("2026-12-20".into());
    assert!(live_at(&d.front, day("2026-12-20")));
    assert!(!live_at(&d.front, day("2026-12-21")));
}
