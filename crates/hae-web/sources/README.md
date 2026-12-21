# Source registry data

Compiled into `hae-web` with `include_str!` (docs/design/WEB-ENGINE.md §3.7). WE5 adds the files:

- `sources.toml`: the registry sources of §3.7.2, in the format of §3.7.1.
- `feeds.toml`: the curated feeds of §3.7.3.
- `docs-hosts.toml`: the documentation host alias table of §3.7.4.

Every entry was checked by hand (one request and the host's `robots.txt`) before it was added; the date of that check
goes in the entry. User additions live in `<config_dir>/web-sources/*.toml`, never in a project.
