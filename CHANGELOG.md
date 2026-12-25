# Changelog

All notable changes to Haecceity are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Fixed (fix-LNX)

- The Linux test target `isolation` compiles in public CI again: its start-probe test no longer sets the process environment
  in an `unsafe` block, which the workspace forbids; it re-runs itself with a cleared environment, as the macOS copy does
  (T83-001, `docs/bugs/T83-001.md`). Test code only.

### Security round T82 (subagents, round B; open findings)
