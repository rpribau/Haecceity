---
name: status-board
description: "Build self-updating status pages from live sources."
version: 0.2.0
author: Example, Hermes-style
license: MIT
platforms: [linux, macos, windows]
metadata:
  hermes:
    tags: [dashboards, automation]
    category: productivity
    related_skills: [kb-api, cloud-docs]
    blueprint:
      schedule: "0 8 * * *"
      prompt: "Load the status-board skill and refresh every board."
---
Refresh each board in turn.
