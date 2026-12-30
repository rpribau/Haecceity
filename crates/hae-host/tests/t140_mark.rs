//! T140 (test-UP3, attack 4): the release mark of UPDATE.md U3 is a variable of whoever builds. The guards of `update.rs`
//! are debug builds only; a `cargo test --release` with `HAE_RELEASE=1` exported would build every test's `hae` with the
//! repository's real address, where no guard runs. This one runs in every profile and stops such a build.

#[test]
fn no_test_build_carries_the_release_mark() {
    assert_ne!(
        option_env!("HAE_RELEASE"),
        Some("1"),
        "this test build has the release mark: unset HAE_RELEASE (only release.yml's step `Build` sets it)"
    );
}
