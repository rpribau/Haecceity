---
name: mail-cli
description: Use when an agent needs an invented mail CLI.
version: 1.0.0
author: Someone (someone1), Example
license: MIT
platforms: [linux, macos, windows]
metadata:
  hermes:
    tags: [Email, CLI]
prerequisites:
  commands: [mail-cli]
required_environment_variables:
  - name: EXAMPLE_MAIL_KEY
    prompt: Mail API key (starts with ex_)
    help: "Create one in the console — or run the signup flow in references/signup.md"
    required_for: "authenticating the CLI; not needed before signup"
    optional: true
---
Send mail with `mail-cli send`.
