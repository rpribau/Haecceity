---
name: cloud-docs
description: "Mail, calendar and documents through an invented CLI."
version: 1.2.0
author: Example Org
license: MIT
platforms: [linux, macos, windows]
required_credential_files:
  - path: example_token.json
    description: OAuth token (created by the setup script)
  - path: example_client.json
    description: OAuth client credentials (downloaded from the console)
metadata:
  hermes:
    tags: [Mail, Calendar, OAuth]
    homepage: https://example.invalid/cloud-docs
---
Run the setup script once, then use the CLI.
