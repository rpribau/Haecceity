//! The shared vocabulary (docs/design/KNOWLEDGE-CORE-2.md §8.2): the lead's verbs as file edits,
//! `version` bumped on each, and the compatibility rule (a rename or merge leaves an alias, so an
//! older label still resolves; nothing is deleted; unknown fields are kept).

use hae_team::vocabulary::*;

const LEAD: &str = "acct:github.com/lead";

fn edit(v: &mut Vocabulary, verb: OntologyVerb) {
    v.apply(&verb, LEAD, "2025-12-18").unwrap();
}

#[test]
fn verbs_edit_the_file_and_bump_the_version() {
    let mut v = Vocabulary::empty();
    edit(
        &mut v,
        OntologyVerb::New {
            label: "Invoice export".into(),
            definition: Some("How invoices leave".into()),
        },
    );
    edit(
        &mut v,
        OntologyVerb::Approve {
            topic: "topic:error-handling".into(),
        },
    );
    assert_eq!(v.version, 2);
    let c = v.concept("invoice-export").unwrap();
    assert_eq!(
        (c.status, c.author.as_deref(), c.since.as_str()),
        (ConceptStatus::Active, Some(LEAD), "2025-12-18")
    );
    assert_eq!(v.concept("error-handling").unwrap().label, "error handling");
    edit(
        &mut v,
        OntologyVerb::Lock {
            slug: "invoice-export".into(),
        },
    );
    assert!(v.concept("invoice-export").unwrap().locked);
    edit(
        &mut v,
        OntologyVerb::Unlock {
            slug: "invoice-export".into(),
        },
    );
    assert!(!v.concept("invoice-export").unwrap().locked);
    // Duplicates, unknown slugs and caps are refused without a bump.
    let before = v.version;
    assert!(
        v.apply(
            &OntologyVerb::New {
                label: "invoice  EXPORT".into(),
                definition: None
            },
            LEAD,
            "x"
        )
        .is_err()
    );
    assert!(
        v.apply(
            &OntologyVerb::Retire {
                slug: "nope".into()
            },
            LEAD,
            "x"
        )
        .is_err()
    );
    assert!(
        v.apply(
            &OntologyVerb::New {
                label: "x".repeat(LABEL_MAX + 1),
                definition: None
            },
            LEAD,
            "x"
        )
        .is_err()
    );
    assert!(
        v.apply(
            &OntologyVerb::New {
                label: "Y".into(),
                definition: Some("d".repeat(DEFINITION_MAX + 1))
            },
            LEAD,
            "x"
        )
        .is_err()
    );
    assert!(
        v.apply(
            &OntologyVerb::Merge {
                from: "error-handling".into(),
                into: "error-handling".into()
            },
            LEAD,
            "x"
        )
        .is_err()
    );
    assert_eq!(v.version, before);
}

#[test]
fn an_older_label_still_resolves() {
    let mut v = Vocabulary::empty();
    edit(
        &mut v,
        OntologyVerb::New {
            label: "Invoice export".into(),
            definition: None,
        },
    );
    edit(
        &mut v,
        OntologyVerb::New {
            label: "Errors".into(),
            definition: None,
        },
    );
    edit(
        &mut v,
        OntologyVerb::New {
            label: "Error model".into(),
            definition: None,
        },
    );
    // A member on version 3 wrote "Invoice export"; the lead renames it at version 4.
    let older = v.clone();
    edit(
        &mut v,
        OntologyVerb::Rename {
            slug: "invoice-export".into(),
            label: "Invoice CSV export".into(),
        },
    );
    assert_eq!(v.resolve("invoice export").unwrap().slug, "invoice-export");
    assert_eq!(
        v.resolve("Invoice CSV-export!").unwrap().slug,
        "invoice-export"
    );
    assert_eq!(
        older.resolve("Invoice export").unwrap().slug,
        "invoice-export"
    );
    // A merge retires `errors` and points its label at `error-model`.
    edit(
        &mut v,
        OntologyVerb::Merge {
            from: "errors".into(),
            into: "error-model".into(),
        },
    );
    assert_eq!(v.resolve("Errors").unwrap().slug, "error-model");
    assert_eq!(v.resolve("errors").unwrap().slug, "error-model");
    let retired = v.concept("errors").unwrap();
    assert_eq!(
        (retired.status, retired.replaced_by.as_deref()),
        (ConceptStatus::Retired, Some("error-model"))
    );
    // Retire keeps the concept (never deleted).
    edit(
        &mut v,
        OntologyVerb::Retire {
            slug: "error-model".into(),
        },
    );
    assert_eq!(v.concepts.len(), 3);
    assert_eq!(v.version, 6);
    // Renaming onto another concept's name is refused.
    assert!(
        v.apply(
            &OntologyVerb::Rename {
                slug: "invoice-export".into(),
                label: "Error model".into()
            },
            LEAD,
            "x"
        )
        .is_err()
    );
}

#[test]
fn unknown_fields_survive_an_edit() {
    let mut v: Vocabulary = serde_json::from_value(serde_json::json!({
        "v": 1, "version": 7, "added_in_v2": {"x": 1},
        "concepts": [{"slug": "a", "label": "A", "status": "active", "since": "2025-12-01", "colour": "blue"}]
    }))
    .unwrap();
    v.check().unwrap();
    edit(&mut v, OntologyVerb::Lock { slug: "a".into() });
    let out = serde_json::to_value(&v).unwrap();
    assert_eq!(out["added_in_v2"]["x"], 1);
    assert_eq!(out["concepts"][0]["colour"], "blue");
    assert_eq!(out["version"], 8);
}

#[test]
fn normalise_and_slugs() {
    assert_eq!(normalise("  Invoice CSV-export! "), "invoice csv export");
    assert_eq!(
        slug_of("Invoice CSV export").as_deref(),
        Some("invoice-csv-export")
    );
    assert_eq!(slug_of("!!"), None);
}

/// T98-009: a retire and a merge are undone, and the names a merge gave away come home.
#[test]
fn a_retired_or_merged_concept_is_restored() {
    let mut v = Vocabulary::empty();
    for label in ["Errors", "Error model"] {
        edit(
            &mut v,
            OntologyVerb::New {
                label: label.into(),
                definition: None,
            },
        );
    }
    let first = v.clone();
    let slug = || "errors".to_owned();
    let into = || "error-model".to_owned();
    let merge = || OntologyVerb::Merge {
        from: slug(),
        into: into(),
    };
    for undone in [merge(), OntologyVerb::Retire { slug: slug() }] {
        edit(&mut v, undone);
        assert_eq!(v.concept("errors").unwrap().status, ConceptStatus::Retired);
        edit(&mut v, OntologyVerb::Restore { slug: slug() });
        assert_eq!(v.resolve("Errors").unwrap().slug, "errors");
        assert_eq!(
            serde_json::to_value(&v.concepts).unwrap(),
            serde_json::to_value(&first.concepts).unwrap()
        );
    }
}

/// T98-010: a verb that would change nothing is refused, so it is never signed and pushed.
#[test]
fn a_verb_that_changes_nothing_is_refused() {
    let mut v = Vocabulary::empty();
    for label in ["a", "b", "c"] {
        edit(
            &mut v,
            OntologyVerb::New {
                label: label.into(),
                definition: None,
            },
        );
    }
    let refuse = |v: &Vocabulary, verb: OntologyVerb, why: &str| {
        let err = v.clone().apply(&verb, LEAD, "x").unwrap_err().to_string();
        assert!(err.contains(why), "{err}");
    };
    let s = |s: &str| s.to_owned();
    refuse(&v, OntologyVerb::Restore { slug: s("a") }, "not retired");
    refuse(&v, OntologyVerb::Unlock { slug: s("a") }, "not locked");
    edit(&mut v, OntologyVerb::Lock { slug: s("a") });
    refuse(&v, OntologyVerb::Lock { slug: s("a") }, "already locked");
    edit(&mut v, OntologyVerb::Retire { slug: s("b") });
    refuse(&v, OntologyVerb::Retire { slug: s("b") }, "already retired");
    let merge = |from: &str, into: &str| OntologyVerb::Merge {
        from: s(from),
        into: s(into),
    };
    refuse(&v, merge("a", "b"), "is retired");
    edit(&mut v, merge("c", "a"));
    refuse(&v, merge("c", "a"), "already merged into a");
}
