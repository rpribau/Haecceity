//! hermes-agent skill shapes (research `hermes-agent.md` §2.3, package SK1): hand-written
//! fixtures shaped like the store skills that failed to load (lists of mappings, 4 nesting levels)
//! load, keep their hermes fields and print no warning beyond truly unsupported fields.

use std::path::{Path, PathBuf};

use hae_config::{ConfigOrigin, SkillInfo, discover_skills};

fn fixtures() -> (Vec<SkillInfo>, Vec<String>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hermes-skills");
    let (skills, _, warnings) = discover_skills(&[(root.clone(), ConfigOrigin::Global)], &|p| {
        p.strip_prefix(&root).unwrap_or(p).display().to_string()
    });
    (skills, warnings)
}

fn get<'a>(skills: &'a [SkillInfo], name: &str) -> &'a SkillInfo {
    skills.iter().find(|s| s.name == name).unwrap()
}

#[test]
fn every_fixture_loads() {
    let (skills, warnings) = fixtures();
    let names: Vec<&str> = skills.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "cloud-docs",
            "diagram-stub",
            "image-flows",
            "kb-api",
            "mac-notes",
            "mail-cli",
            "status-board",
            "vendor-module"
        ]
    );
    // Only the stray `setup` field warns; version, author, platforms, prerequisites,
    // required_* and nested metadata are hermes fields.
    assert_eq!(
        warnings,
        ["creative/image-flows/SKILL.md: field `setup` is not supported; ignored"]
    );
}

#[test]
fn hermes_fields_are_kept() {
    let (skills, _) = fixtures();
    let notes = get(&skills, "mac-notes");
    assert_eq!(notes.version.as_deref(), Some("1.0.1"));
    assert_eq!(notes.authors, ["Example Author"]);
    assert_eq!(notes.platforms, ["macos"]);
    assert_eq!(notes.tags, ["Notes", "macOS"]);
    assert_eq!(
        notes.fields["prerequisites"],
        serde_json::json!({"commands": ["notes-cli"]})
    );
    let images = get(&skills, "image-flows");
    assert_eq!(images.authors, ["first-dev", "second-dev", "third-dev"]);
    assert_eq!(images.tags, ["images", "diffusion"]);
    let docs = get(&skills, "cloud-docs");
    assert_eq!(
        docs.fields["required_credential_files"][1]["path"],
        "example_client.json"
    );
    let mail = get(&skills, "mail-cli");
    let env = &mail.fields["required_environment_variables"][0];
    assert_eq!(env["name"], "EXAMPLE_MAIL_KEY");
    assert_eq!(env["optional"], true);
    let kb = get(&skills, "kb-api");
    assert_eq!(
        kb.fields["required_environment_variables"][1]["required_for"],
        "remote instances"
    );
    let board = get(&skills, "status-board");
    assert_eq!(
        board.fields["metadata"]["hermes"]["blueprint"]["schedule"],
        "0 8 * * *"
    );
    let stub = get(&skills, "diagram-stub");
    assert_eq!(
        stub.fields["metadata"]["hermes"]["upstream"]["repo"],
        "example/diagram"
    );
    // The standard's `metadata` (string values and a list) is kept as is.
    let vendor = get(&skills, "vendor-module");
    assert_eq!(vendor.fields["metadata"]["tags"][1], "modules");
    assert!(vendor.version.is_none() && vendor.authors.is_empty());
    // Readiness by name (SK2): the command is missing, the optional key is not needed.
    assert_eq!(mail.needs, ["mail-cli"]);
    assert!(vendor.needs.is_empty());
    assert_eq!(
        hae_config::readiness(mail, hae_config::BUILTIN_TOOLS),
        Err("needs: mail-cli".to_owned())
    );
    assert!(Path::new(&vendor.file).ends_with("vendor-module/SKILL.md"));
}
