---
name: kb-api
description: Query and edit an invented knowledge base via its API.
version: 1.0.0
author: Example
license: MIT
platforms: [linux, macos, windows]
metadata:
  hermes:
    tags: [Notes, API]
    related_skills: [mac-notes]
prerequisites:
  env_vars: [EXAMPLE_KB_TOKEN]
  commands: [curl, jq]
required_environment_variables:
  - name: EXAMPLE_KB_TOKEN
    prompt: Knowledge base API token
    help: "Settings > About"
  - name: EXAMPLE_KB_URL
    prompt: Instance URL (default http://127.0.0.1:9999)
    required_for: remote instances
---
Use `curl` with the token header.
