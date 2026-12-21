# Contributing

Issues are welcome: bug reports, questions and ideas, through the templates on the Issues tab.

Outside pull requests are not accepted during 0.3.x. The project is young and still changes shape quickly; a pull
request would be closed unreviewed, so please open an issue instead and describe the change you would make.

Security problems never go in a public issue: see [SECURITY.md](SECURITY.md).

To build and test locally, see "Building from source" in the [README](README.md#building-from-source). The gate is
`cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
