//! Trust items, their definition hash and the store of remembered approvals
//! (docs/design/TRUST-WITHOUT-CODE.md §4.3, §4.4).
//!
//! The hash is SHA-256 of `"hae-trust-v1\n"` + the [`TrustItem`] as JSON with sorted keys and
//! no whitespace. The store is `<state_dir>/trust/<sha256 of the canonical project root>/`, one
//! `<kind>.<id>.json` file per remembered approval, written to `<name>.tmp` and renamed, mode 0600
//! in 0700 directories. It is read once, by [`TrustStore::open`]: a file written by anything but
//! this process's own [`TrustStore::remember`] counts at the next start only. Anything unreadable,
//! malformed, for another project or for another hash approves nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use hae_config::{CommandConfig, HookConfig, LoadedConfig, LspServerConfig, McpServerConfig};
use hae_protocol::{McpTrust, TrustDefinition, TrustItem, TrustKind};

use crate::permission::{argv_files, bound_files};

/// The prefix of every hashed text; a new serialisation gets a new version.
const HASH_PREFIX: &str = "hae-trust-v1\n";
/// The store file format.
pub const TRUST_STORE_VERSION: u32 = 1;
/// A store file larger than this is not read.
const MAX_ENTRY: u64 = 64 * 1024;
/// Programs that fetch the code they run: such an item's content is not bound (§4.3).
const FETCHERS: &[&str] = &["npx", "pnpx", "uvx", "pipx", "bunx"];
/// Programs whose sub-command fetches or installs the code it runs (T42-003): `pnpm dlx`,
/// `npm exec`, `uv run --with`, `deno run <url>`, `docker run <image>` and the like. The
/// sub-command is the first word after the program that is not an option.
const FETCHING_SUBCOMMANDS: &[(&str, &[&str])] = &[
    ("npm", &["exec", "x", "init", "create", "install", "i"]),
    ("pnpm", &["dlx", "exec", "create", "add", "install"]),
    ("yarn", &["dlx", "create", "add"]),
    ("bun", &["x", "create", "add", "install"]),
    ("deno", &["run", "x", "install", "eval"]),
    ("uv", &["run", "tool", "pip"]),
    ("pip", &["install"]),
    ("pip3", &["install"]),
    ("go", &["run", "install"]),
    ("cargo", &["install"]),
    ("gem", &["install"]),
    ("docker", &["run", "pull"]),
    ("podman", &["run", "pull"]),
];
/// Environment variables that make a program load code from elsewhere (T42-003).
const CODE_ENV: &[&str] = &[
    "NODE_OPTIONS",
    "NODE_PATH",
    "PYTHONPATH",
    "PYTHONSTARTUP",
    "PYTHONHOME",
    "PYTHONUSERBASE",
    "PERL5OPT",
    "PERL5LIB",
    "RUBYOPT",
    "RUBYLIB",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "BASH_ENV",
    "ENV",
    "ZDOTDIR",
];

/// ST7a: whether a variable named `name` makes the program it is given to run other code.
pub fn loads_code(name: &str) -> bool {
    name == "PATH" || CODE_ENV.contains(&name)
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// `value` as JSON with every object's keys sorted (by bytes) and no whitespace. Independent of
/// insertion order (`serde_json` `preserve_order` is on in this workspace).
fn canonical(value: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match value {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (i, (key, value)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::from(key.as_str()).to_string());
                out.push(':');
                canonical(value, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

/// The text the hash is taken of: the version prefix and the item's canonical JSON.
pub fn hashed_text(item: &TrustItem) -> String {
    let value = serde_json::to_value(item).expect("a TrustItem always serialises");
    let mut out = HASH_PREFIX.to_owned();
    canonical(&value, &mut out);
    out
}

/// The definition hash of `item` (§4.3): lowercase hex SHA-256.
pub fn item_hash(item: &TrustItem) -> String {
    sha256_hex(hashed_text(item).as_bytes())
}

/// SHA-256 of the sorted `[name, value]` header list: covers values without showing them.
fn headers_hash(headers: &BTreeMap<String, String>) -> String {
    let pairs: Vec<[&str; 2]> = headers
        .iter()
        .map(|(n, v)| [n.as_str(), v.as_str()])
        .collect();
    sha256_hex(serde_json::to_string(&pairs).unwrap_or_default().as_bytes())
}

/// The MC2 options that can widen an approved server, and MC6's `oauth` (TR3 rule: anything that
/// can widen what a server does or receives is hashed; `startup_timeout_ms` and `tool_timeout_ms`
/// only change timing and are not).
fn limits(options: &hae_config::McpServerOptions) -> hae_protocol::McpLimits {
    hae_protocol::McpLimits {
        include: options.include.clone(),
        exclude: options.exclude.clone(),
        max_output_chars: options.max_output_chars,
        required: options.required,
        oauth: hae_protocol::McpOAuthTrust {
            client_id: options.oauth.client_id.clone(),
            client_metadata_url: options.oauth.client_metadata_url.clone(),
            callback_port: options.oauth.callback_port,
            scope: options.oauth.scope.clone(),
        },
    }
}

/// The item's content is not bound: something in it fetches or loads code at run time, or a named
/// file was not checked. The detail view says `content not bound: updates are not checked`.
///
/// Every word of the command is read, through `sh -c`, `env`, `cd … &&`, pipes and the other
/// wrappers (T42-003): a package fetcher (`npx`, `uvx`, …), a fetching sub-command (`pnpm dlx`,
/// `npm exec`, `uv run`, `docker run`, …), a URL or `npm:`/`jsr:` specifier, or an assignment
/// of a code-loading variable (`NODE_OPTIONS=…`) marks it, as does such a variable in the
/// item's environment. A shell text hae cannot parse is marked too: what cannot be read
/// is not shown as bound.
pub fn content_not_bound(item: &TrustItem) -> bool {
    let loads_code =
        |env: &BTreeMap<String, String>| env.keys().any(|k| CODE_ENV.contains(&k.as_str()));
    let fetches = match &item.definition {
        TrustDefinition::Mcp {
            server:
                McpTrust::Local {
                    command,
                    environment,
                    ..
                },
        } => loads_code(environment) || argv_fetches(command),
        TrustDefinition::Lsp { command, env, .. } => loads_code(env) || argv_fetches(command),
        TrustDefinition::Hook { command, .. } | TrustDefinition::Verify { command, .. } => {
            shell_fetches(command)
        }
        TrustDefinition::Command { shell, .. } => shell.iter().any(|s| shell_fetches(s)),
        _ => false,
    };
    fetches
        || item
            .files
            .iter()
            .any(|(path, hash)| path.is_empty() || !is_hex_hash(hash))
}

/// An argv fetches: any element, or any word of an element read as shell text (an `sh -c`
/// script, an `env` assignment), does.
fn argv_fetches(argv: &[String]) -> bool {
    let mut words: Vec<String> = argv.to_vec();
    for element in argv {
        words.extend(raw_words(element));
        if let Some((parsed, _)) = hae_tools::builtin::shell_words(element, &[], None) {
            words.extend(parsed);
        }
    }
    words_fetch(&words)
}

/// Shell text fetches; text that does not parse counts as fetching (it cannot be read).
fn shell_fetches(text: &str) -> bool {
    let Some((mut words, _)) = hae_tools::builtin::shell_words(text, &[], None) else {
        return true;
    };
    words.extend(raw_words(text));
    words_fetch(&words)
}

/// `text` split at blanks, quotes and shell punctuation, as written: catches words the parser
/// leaves out (an assignment holding an expansion, a word inside `$(…)`).
fn raw_words(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || "'\"`;&|()<>{}$".contains(c))
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn words_fetch(words: &[String]) -> bool {
    words.iter().enumerate().any(|(i, word)| {
        let base = word.rsplit('/').next().unwrap_or(word);
        let sub = || words[i + 1..].iter().find(|w| !w.starts_with('-'));
        FETCHERS.contains(&base)
            || ["http://", "https://", "npm:", "jsr:", "git+", "github:"]
                .iter()
                .any(|p| word.starts_with(p))
            || word
                .split_once('=')
                .is_some_and(|(name, _)| CODE_ENV.contains(&name))
            || FETCHING_SUBCOMMANDS.iter().any(|(program, subs)| {
                *program == base && sub().is_some_and(|w| subs.contains(&w.as_str()))
            })
    })
}

fn is_hex_hash(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// What a trust item is built from: the project root and, per config entry, the `{env:}` names
/// it read, its defining file and plugin (`LoadedConfig::project_env_reads`, `project_origins`,
/// `plugins`).
#[derive(Debug, Clone, Default)]
pub struct TrustContext {
    pub root: PathBuf,
    pub env_reads: BTreeMap<String, BTreeSet<String>>,
    pub origins: BTreeMap<String, (String, Option<String>)>,
    /// Plugin name → manifest version.
    pub plugin_versions: BTreeMap<String, Option<String>>,
    /// Project plugins (TR5): name → its folder; each is one trust item.
    pub project_plugins: BTreeMap<String, PathBuf>,
    /// T44-014: what the substitutions read, so a trust item is shown as written.
    pub written: WrittenForm,
}

/// How a value a `{env:}`/`{file:}` substitution produced leaves the engine, by the ROLE of the
/// field it is in (T44-014, T44-016). Every field of a shown trust item declares one
/// (`TrustState::written_item`):
///
/// - [`Role::Secret`] (an env value, a header, a key): shown as written (`{file:.env}`,
///   `{env:NAME}`), never the value read;
/// - [`Role::Runs`] (a command, its arguments, a hook body, a script, a template, a URL): shown as
///   what runs, every `{file:}` content in full and the file named on the item's `files`, except
///   the parts that are secrets inside it: an `{env:}` value (the person's own, never the
///   repository's) and a `{file:}` value that is one plain word after a key's name
///   (`--token {file:t}`, `?key=…`, `user:…@`).
#[derive(Debug, Clone, Default)]
pub struct WrittenForm {
    /// Per config entry (`mcp.<name>`, `hooks.<id>`, …): resolved string → its parts
    /// (`LoadedConfig::written`).
    pub entries: BTreeMap<String, hae_config::Written>,
    /// Every inserted value of 4 bytes or more and every API key's value → its placeholder,
    /// longest first (`LoadedConfig::substitutions`): for text built from a substituted string.
    pub values: Vec<(String, String)>,
}

/// What a string of a trust item is; decides how [`WrittenForm`] shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Secret,
    Runs,
}

/// Names that mark the value after them as a credential (`--api-key`, `token=`, `Bearer`).
const SECRET_NAMES: &[&str] = &[
    "token",
    "key",
    "secret",
    "pass",
    "pwd",
    "auth",
    "bearer",
    "credential",
    "cookie",
];

/// The roles' rules for the strings of one item: `entries` are its config entries; `read`
/// collects each file a [`Role::Runs`] field shows (path → SHA-256 of what was read).
pub struct Shower<'a> {
    form: &'a WrittenForm,
    entries: &'a [String],
    pub read: BTreeMap<String, String>,
}

impl WrittenForm {
    pub fn shower<'a>(&'a self, entries: &'a [String]) -> Shower<'a> {
        Shower {
            form: self,
            entries,
            read: BTreeMap::new(),
        }
    }

    /// The JSON `value` with every string shown as a [`Role::Secret`]: for text that is not a
    /// field of an item (metadata), so nothing new leaves resolved.
    pub fn show(&self, value: &mut serde_json::Value, entries: &[String]) {
        let mut shower = self.shower(entries);
        shower.json(Role::Secret, value, "");
    }
}

impl<'a> Shower<'a> {
    fn pieces(&self, text: &str) -> Option<&'a [hae_config::Piece]> {
        let form: &'a WrittenForm = self.form;
        self.entries
            .iter()
            .find_map(|key| form.entries.get(key)?.get(text))
            .map(Vec::as_slice)
    }

    /// `text` in `role`; `before` is what precedes it (the argument before it, the JSON key).
    pub fn text(&mut self, role: Role, text: &str, before: &str) -> String {
        if let Some(pieces) = self.pieces(text) {
            return self.pieces_shown(role, pieces, before);
        }
        // A string joined from several (an LSP command line): each word that was one.
        let mut prev = before.to_owned();
        let mut out = Vec::new();
        for word in text.split(' ') {
            let shown = match self.pieces(word) {
                Some(pieces) if !word.is_empty() => self.pieces_shown(role, pieces, &prev),
                _ => word.to_owned(),
            };
            prev = word.to_owned();
            out.push(shown);
        }
        let mut out = out.join(" ");
        // Text built from a substituted string: no value it may hold leaves; in what runs, only
        // the secrets (the environment's values) are put back.
        for (inserted, placeholder) in &self.form.values {
            if (role == Role::Secret
                || placeholder.starts_with("{env:")
                || hae_config::secrets::holds_reference(placeholder))
                && out.contains(inserted.as_str())
            {
                out = out.replace(inserted.as_str(), placeholder);
            }
        }
        out
    }

    fn pieces_shown(&mut self, role: Role, pieces: &[hae_config::Piece], before: &str) -> String {
        use hae_config::Piece;
        let mut out = String::new();
        for (i, piece) in pieces.iter().enumerate() {
            let shown = match (role, piece) {
                (_, Piece::Text(text)) => text.clone(),
                (Role::Secret, _) | (Role::Runs, Piece::Env { .. }) => piece.written(),
                (Role::Runs, Piece::File { read, value, .. }) => {
                    let after = match pieces.get(i + 1) {
                        Some(Piece::Text(text)) => text.as_str(),
                        _ => "",
                    };
                    let prefix = if out.is_empty() { before } else { &out };
                    // ST7a: a secret typed in the page is never shown, whatever reads it.
                    if hae_config::secrets::holds_reference(&piece.written())
                        || (credential(prefix, after) && plain_word(value))
                    {
                        piece.written()
                    } else {
                        if let Some(read) = read {
                            self.read.insert(
                                read.to_string_lossy().into_owned(),
                                sha256_hex(value.as_bytes()),
                            );
                        }
                        value.clone()
                    }
                }
            };
            out.push_str(&shown);
        }
        out
    }

    /// An argument vector in `role`: each argument's `before` is the one before it.
    pub fn argv(&mut self, role: Role, argv: &[String]) -> Vec<String> {
        let mut before = "";
        argv.iter()
            .map(|arg| {
                let shown = self.text(role, arg, before);
                before = arg;
                shown
            })
            .collect()
    }

    pub fn opt(&mut self, role: Role, text: Option<&String>) -> Option<String> {
        text.map(|t| self.text(role, t, ""))
    }

    pub fn list(&mut self, role: Role, items: &[String]) -> Vec<String> {
        items.iter().map(|t| self.text(role, t, "")).collect()
    }

    /// A map whose keys are names (shown as they are) and whose values are `role(name)`.
    pub fn map(
        &mut self,
        role: impl Fn(&str) -> Role,
        map: &BTreeMap<String, String>,
    ) -> BTreeMap<String, String> {
        map.iter()
            .map(|(k, v)| (k.clone(), self.text(role(k), v, k)))
            .collect()
    }

    /// Every string of a JSON value in `role`; an object's key is what precedes its value.
    pub fn json(&mut self, role: Role, value: &mut serde_json::Value, before: &str) {
        match value {
            serde_json::Value::String(text) => *text = self.text(role, text, before),
            serde_json::Value::Array(items) => {
                items.iter_mut().for_each(|v| self.json(role, v, before));
            }
            serde_json::Value::Object(map) => {
                for (key, v) in map.iter_mut() {
                    self.json(role, v, key);
                }
            }
            _ => {}
        }
    }
}

/// The role of an environment variable's value: a secret, unless the variable makes a program
/// load code (`NODE_OPTIONS`, `LD_PRELOAD`, …), which runs.
pub fn env_role(name: &str) -> Role {
    if CODE_ENV.contains(&name) {
        Role::Runs
    } else {
        Role::Secret
    }
}

/// True when the value between `prefix` and `after` sits where a credential goes: after a key's
/// name (`--token `, `api_key=`, `Authorization: Bearer `), or as a URL's user information.
fn credential(prefix: &str, after: &str) -> bool {
    if after.starts_with('@') {
        return true;
    }
    let name = prefix
        .trim_end_matches([' ', '=', ':', '"', '\''])
        .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    !name.is_empty() && SECRET_NAMES.iter().any(|s| name.contains(s))
}

/// One word nothing reads as code: no space, quote or shell syntax.
fn plain_word(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._~+/=:,@%".contains(c))
}

/// The config entry whose strings make trust item `kind`/`id` (the keys of
/// [`WrittenForm::entries`]); `None` for kinds not read from the config.
pub fn entry_key(kind: TrustKind, id: &str) -> Option<String> {
    match kind {
        TrustKind::Mcp => Some(format!("mcp.{id}")),
        TrustKind::Hook => Some(format!("hooks.{id}")),
        TrustKind::Lsp => Some(format!("lsp.servers.{id}")),
        TrustKind::Verify => Some("verify.command".to_owned()),
        TrustKind::Command => Some(format!("command.{id}")),
        _ => None,
    }
}

impl TrustContext {
    pub fn new(loaded: &LoadedConfig) -> Self {
        Self {
            root: loaded.project_root.clone(),
            env_reads: loaded.project_env_reads.clone(),
            origins: loaded.project_origins.clone(),
            plugin_versions: loaded
                .plugins
                .iter()
                .map(|p| (p.name.clone(), p.version.clone()))
                .collect(),
            project_plugins: loaded
                .plugins
                .iter()
                .filter(|p| p.origin == hae_config::ConfigOrigin::Project)
                .map(|p| (p.name.clone(), p.dir.clone()))
                .collect(),
            written: WrittenForm {
                entries: loaded.written.clone(),
                values: loaded.substitutions.clone(),
            },
        }
    }

    /// An item of config entry `key` (`mcp.<name>`, `hooks.<id>`, …) with its common fields.
    fn item(
        &self,
        key: &str,
        id: &str,
        files: BTreeMap<String, String>,
        cwd: Option<&Path>,
        definition: TrustDefinition,
    ) -> TrustItem {
        let mut sources = Vec::new();
        if let Some((file, plugin)) = self.origins.get(key) {
            sources.push(file.clone());
            if let Some(name) = plugin {
                sources.push(match self.plugin_versions.get(name) {
                    Some(Some(version)) => format!("plugin {name}@{version}"),
                    _ => format!("plugin {name}"),
                });
            }
        }
        TrustItem {
            id: id.to_owned(),
            sources,
            env_reads: self
                .env_reads
                .get(key)
                .into_iter()
                .flatten()
                .cloned()
                .collect(),
            files,
            cwd_resolved: cwd.map(|c| {
                c.canonicalize()
                    .unwrap_or_else(|_| c.to_path_buf())
                    .to_string_lossy()
                    .into_owned()
            }),
            definition,
        }
    }

    /// Project MCP server `name`.
    pub fn mcp(&self, name: &str, server: &McpServerConfig) -> TrustItem {
        let (server, files, cwd) = match server {
            McpServerConfig::Local {
                command,
                cwd,
                environment,
                enabled,
                timeout_ms,
                options,
            } => {
                let base = cwd
                    .as_ref()
                    .map_or(self.root.clone(), |c| self.root.join(c));
                let files = argv_files(command, &base, &self.root);
                let server = McpTrust::Local {
                    command: command.clone(),
                    cwd: cwd.as_ref().map(|c| c.to_string_lossy().into_owned()),
                    environment: environment.clone(),
                    timeout_ms: *timeout_ms,
                    enabled: *enabled,
                    limits: limits(options),
                };
                (server, files, Some(base))
            }
            McpServerConfig::Remote {
                url,
                headers,
                enabled,
                timeout_ms,
                options,
            } => {
                let server = McpTrust::Remote {
                    url: url.clone(),
                    header_names: headers.keys().cloned().collect(),
                    headers_hash: headers_hash(headers),
                    timeout_ms: *timeout_ms,
                    enabled: *enabled,
                    limits: limits(options),
                };
                (server, BTreeMap::new(), None)
            }
        };
        self.item(
            &format!("mcp.{name}"),
            name,
            files,
            cwd.as_deref(),
            TrustDefinition::Mcp { server },
        )
    }

    /// T54B: server `name` of the person's `mcp.json` (`source`): [`Self::mcp`] with no project
    /// in it, so one approval holds in every project. Files its command names are bound wherever
    /// they are; it runs where it always did (no `cwd_resolved`); `env_reads` are the `{env:}`
    /// names it reads (what the ask shows: a header that carries a model key says so).
    ///
    /// T85-003: but a program with no folder that [`reads_open_folder`] is bound to this project:
    /// its files are looked for in the root, it starts there, and another project asks.
    pub fn user_mcp(&self, name: &str, server: &McpServerConfig, source: &Path) -> TrustItem {
        let bound = matches!(server, McpServerConfig::Local { cwd: None, command, environment, .. }
            if reads_open_folder(command, environment));
        let anywhere = TrustContext {
            root: if bound {
                self.root.clone()
            } else {
                PathBuf::from("/")
            },
            ..TrustContext::default()
        };
        let mut item = anywhere.mcp(name, server);
        if !bound && matches!(server, McpServerConfig::Local { cwd: None, .. }) {
            item.cwd_resolved = None;
        }
        item.sources = vec![source.display().to_string()];
        item.env_reads = (self.written.entries.get(&format!("mcp.{name}")).into_iter())
            .flat_map(|written| written.values().flatten())
            .filter_map(|piece| match piece {
                hae_config::Piece::Env { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        item
    }

    /// Project hook `id`; its files as the hook runner binds them (`$HAE_PROJECT_DIR`,
    /// `$HAE_PLUGIN_DIR`).
    pub fn hook(&self, id: &str, hook: &HookConfig) -> TrustItem {
        let definition = TrustDefinition::Hook {
            event: hook.event.as_str().to_owned(),
            tools: hook.tools.clone(),
            command: hook.command.clone(),
            timeout_ms: hook.timeout_ms,
            enabled: hook.enabled,
        };
        self.item(
            &format!("hooks.{id}"),
            id,
            self.shell_files(&hook.command, hook.plugin_dir.as_deref()),
            Some(&self.root),
            definition,
        )
    }

    /// Project LSP server `id`, started as `command` (the configured one or the built-in's).
    pub fn lsp(&self, id: &str, server: &LspServerConfig, command: &[String]) -> TrustItem {
        let definition = TrustDefinition::Lsp {
            command: command.to_vec(),
            env: server.env.clone(),
            extensions: server.extensions.clone(),
            initialization: server.initialization.clone(),
            enabled: server.enabled,
        };
        self.item(
            &format!("lsp.servers.{id}"),
            id,
            argv_files(command, &self.root, &self.root),
            Some(&self.root),
            definition,
        )
    }

    /// The project `verify.command`.
    pub fn verify(&self, command: &str, timeout_ms: u64) -> TrustItem {
        let definition = TrustDefinition::Verify {
            command: command.to_owned(),
            timeout_ms,
        };
        self.item(
            "verify.command",
            "verify.command",
            self.shell_files(command, None),
            Some(&self.root),
            definition,
        )
    }

    /// Project command `name`: the template with `$ARGUMENTS` as written and its `` !`…` ``
    /// commands in order (§4.6).
    pub fn command(&self, name: &str, command: &CommandConfig) -> TrustItem {
        let shell = shell_substitutions(&command.template);
        let files = bound_files(&shell.join("\n"), &self.root, &[&self.root], &[]);
        let definition = TrustDefinition::Command {
            template: command.template.clone(),
            shell,
            agent: command.agent.clone(),
        };
        self.item(
            &format!("command.{name}"),
            name,
            files,
            Some(&self.root),
            definition,
        )
    }

    fn shell_files(&self, script: &str, plugin_dir: Option<&Path>) -> BTreeMap<String, String> {
        let project = self.root.to_string_lossy();
        let plugin = plugin_dir.map(|d| d.to_string_lossy());
        let mut vars = vec![("HAE_PROJECT_DIR", project.as_ref())];
        let mut dirs = vec![self.root.as_path()];
        if let (Some(dir), Some(name)) = (plugin_dir, &plugin) {
            vars.push(("HAE_PLUGIN_DIR", name.as_ref()));
            dirs.push(dir);
        }
        bound_files(script, &self.root, &dirs, &vars)
    }
}

/// The `` !`cmd` `` texts of `template`, in order, as written.
pub(crate) fn shell_substitutions(template: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find("!`") {
        let Some(len) = rest[start + 2..].find('`') else {
            break;
        };
        out.push(rest[start + 2..start + 2 + len].to_owned());
        rest = &rest[start + 2 + len + 1..];
    }
    out
}

/// Project plugin `name`: one item for the set (§4.8). `manifest` is the bytes of its
/// `plugin.jsonc`, `items` what it contributes (each hashed into the set).
pub fn plugin_item(
    name: &str,
    version: Option<&str>,
    manifest: &[u8],
    source: &str,
    items: &[TrustItem],
) -> TrustItem {
    TrustItem {
        id: name.to_owned(),
        sources: vec![source.to_owned()],
        env_reads: Vec::new(),
        files: BTreeMap::new(),
        cwd_resolved: None,
        definition: TrustDefinition::Plugin {
            name: name.to_owned(),
            version: version.map(str::to_owned),
            manifest_hash: sha256_hex(manifest),
            items: items
                .iter()
                .map(|i| (format!("{}.{}", i.kind().as_str(), i.id), item_hash(i)))
                .collect(),
        },
    }
}

/// Installed skill `name` in `dir` (§4.7): the content hash over every file sorted by relative
/// path, caches left out; a symbolic link is hashed by its target text and the content of the
/// file it reaches (T42-004). A link to a folder is not followed: the item says so as a "not
/// checked" file, so the screen marks it `content not bound`.
pub fn skill_item(
    name: &str,
    source: &str,
    dir: &Path,
    trust_level: &str,
) -> std::io::Result<TrustItem> {
    let (content_hash, unbound) = skill_content(dir)?;
    Ok(TrustItem {
        id: name.to_owned(),
        sources: vec![source.to_owned()],
        env_reads: Vec::new(),
        files: unbound
            .map(|reason| BTreeMap::from([(String::new(), reason.to_owned())]))
            .unwrap_or_default(),
        cwd_resolved: None,
        definition: TrustDefinition::Skill {
            source: source.to_owned(),
            content_hash,
            trust_level: trust_level.to_owned(),
        },
    })
}

/// A lead's publishing key seen for the first time (docs/design/KNOWLEDGE-CORE-2.md §8.3 e; TK0):
/// one item per key, id the fingerprint, remembered in [`TrustStore::team`] of `team_hash`.
pub fn team_key_item(team_hash: &str, account: &str, key_fingerprint: &str) -> TrustItem {
    TrustItem {
        id: key_fingerprint.to_owned(),
        sources: vec![format!("team:{team_hash}")],
        env_reads: Vec::new(),
        files: BTreeMap::new(),
        cwd_resolved: None,
        definition: TrustDefinition::TeamKey {
            account: account.to_owned(),
            key_fingerprint: key_fingerprint.to_owned(),
        },
    }
}

/// SHA-256 over `[relative path, kind, SHA-256 of content]` for every entry under `dir`, sorted by
/// path. Every entry counts, caches and dotfiles included (T45-002: Python runs `.pyc` files and
/// `__pycache__`; a cache written by a run makes the skill pending again, which fails closed). An unreadable entry is an error: the skill is not approvable rather than hashed partly.
pub fn skill_content_hash(dir: &Path) -> std::io::Result<String> {
    skill_content(dir).map(|(hash, _)| hash)
}

/// [`skill_content_hash`], and why part of the content is not bound (a link to a folder).
fn skill_content(dir: &Path) -> std::io::Result<(String, Option<&'static str>)> {
    fn walk(
        dir: &Path,
        rel: &str,
        out: &mut Vec<[String; 3]>,
        unbound: &mut Option<&'static str>,
    ) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = format!("{rel}{name}");
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                let target = std::fs::read_link(entry.path())?;
                let target = target.to_string_lossy();
                // The file the link reaches is bound by its content (T42-004); a folder is not
                // followed (loops, reads outside), and a missing target binds its absence.
                let content = match std::fs::metadata(entry.path()) {
                    Ok(m) if m.is_file() => sha256_hex(&std::fs::read(entry.path())?),
                    Ok(_) => {
                        *unbound =
                            Some("a link in the skill points to a folder, which is not followed");
                        "folder".to_owned()
                    }
                    Err(_) => "missing".to_owned(),
                };
                let text = format!("{target}\n{content}");
                out.push([path, "link".into(), sha256_hex(text.as_bytes())]);
            } else if kind.is_dir() {
                walk(&entry.path(), &format!("{path}/"), out, unbound)?;
            } else {
                let bytes = std::fs::read(entry.path())?;
                out.push([path, "file".into(), sha256_hex(&bytes)]);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    let mut unbound = None;
    walk(dir, "", &mut files, &mut unbound)?;
    files.sort();
    let hash = sha256_hex(serde_json::to_string(&files).unwrap_or_default().as_bytes());
    Ok((hash, unbound))
}

/// One line per file of an installed skill for its detail view (§4.7): relative path, size,
/// the start of its SHA-256, its language and whether it is executable (mode bit or `#!`).
/// Every file, as in [`skill_content_hash`] (T45-002: nothing is left out by name); a link is
/// shown with its target.
pub fn skill_files(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = format!("{rel}{name}");
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                let target = std::fs::read_link(entry.path()).unwrap_or_default();
                out.push(format!("{path} -> {} (link)", target.display()));
            } else if kind.is_dir() {
                walk(&entry.path(), &format!("{path}/"), out);
            } else if let Ok(bytes) = std::fs::read(entry.path()) {
                let shebang = bytes.starts_with(b"#!");
                #[cfg(unix)]
                let mode = entry.metadata().is_ok_and(|m| {
                    std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0
                });
                #[cfg(not(unix))]
                let mode = false;
                let mut notes = Vec::new();
                if let Some(language) = language(&path, &bytes) {
                    notes.push(language);
                }
                if mode || shebang {
                    notes.push("executable");
                }
                let notes = if notes.is_empty() {
                    String::new()
                } else {
                    format!("  [{}]", notes.join(", "))
                };
                out.push(format!(
                    "{path}  {} bytes  sha256 {}…{notes}",
                    bytes.len(),
                    &sha256_hex(&bytes)[..12]
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out);
    out
}

/// The language of a file that can run, by extension or `#!` line.
pub fn language(path: &str, head: &[u8]) -> Option<&'static str> {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    let by_ext = match ext.as_deref() {
        Some("py") => Some("python"),
        Some("sh" | "bash" | "zsh") => Some("shell"),
        Some("js" | "mjs" | "cjs") => Some("javascript"),
        Some("ts") => Some("typescript"),
        Some("rb") => Some("ruby"),
        Some("pl") => Some("perl"),
        Some("ps1") => Some("powershell"),
        _ => None,
    };
    by_ext.or_else(|| {
        let line = head.split(|b| *b == b'\n').next()?;
        let line = String::from_utf8_lossy(line);
        let line = line.strip_prefix("#!")?;
        [
            ("python", "python"),
            ("node", "javascript"),
            ("ruby", "ruby"),
            ("perl", "perl"),
            ("sh", "shell"),
        ]
        .into_iter()
        .find(|(word, _)| line.contains(word))
        .map(|(_, lang)| lang)
    })
}

/// The fields a stored approval keeps to say what changed since (§4.4 rule 3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalFields {
    pub command: Option<String>,
    pub url: Option<String>,
    pub files: BTreeMap<String, String>,
}

impl ApprovalFields {
    pub fn of(item: &TrustItem) -> Self {
        let (command, url) = match &item.definition {
            TrustDefinition::Mcp {
                server: McpTrust::Local { command, .. },
            }
            | TrustDefinition::Lsp { command, .. } => (Some(command.join(" ")), None),
            TrustDefinition::Mcp {
                server: McpTrust::Remote { url, .. },
            } => (None, Some(url.clone())),
            TrustDefinition::Hook { command, .. } | TrustDefinition::Verify { command, .. } => {
                (Some(command.clone()), None)
            }
            TrustDefinition::Command { template, .. } => (Some(template.clone()), None),
            TrustDefinition::Plugin { name, version, .. } => (
                Some(format!("{name}@{}", version.as_deref().unwrap_or("-"))),
                None,
            ),
            TrustDefinition::Skill { source, .. } => (Some(source.clone()), None),
            TrustDefinition::TeamKey {
                account,
                key_fingerprint,
            } => (Some(format!("{account} {key_fingerprint}")), None),
        };
        Self {
            command,
            url,
            files: item.files.clone(),
        }
    }

    /// The fields and files that differ from `now`: `command`, `url`, or a file path.
    pub fn changed(&self, now: &Self) -> Vec<String> {
        let mut out = Vec::new();
        if self.command != now.command {
            out.push("command".to_owned());
        }
        if self.url != now.url {
            out.push("url".to_owned());
        }
        if let Some(file) = crate::permission::changed_file(&self.files, &now.files) {
            out.push(file);
        }
        out
    }
}

/// One remembered approval, the content of one store file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredApproval {
    pub v: u32,
    /// The canonical project root it was approved in.
    pub project: String,
    pub kind: TrustKind,
    pub id: String,
    pub hash: String,
    /// Seconds since the Unix epoch.
    pub approved_at: u64,
    /// One line shown in the list.
    pub summary: String,
    pub fields: ApprovalFields,
    /// T85-003, user store only: the hash of a server's definition without its folder and files,
    /// for an approval that is bound to a project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// T85-003: hashes of the same `definition` approved in other projects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<String>,
}

/// The most projects one server of the person's list keeps its approval in.
const MAX_ELSEWHERE: usize = 32;

impl StoredApproval {
    /// Whether this approval is for an item of `hash`.
    pub fn holds(&self, hash: &str) -> bool {
        self.hash == hash || self.elsewhere.iter().any(|h| h == hash)
    }
}

/// T85-003: whether a program started with no folder could read a file of the open project.
/// A file cannot be told from a word, so every word after the program counts, unless it is a
/// flag, a number, a full path or an address. A word with blanks (a shell's script) and an
/// environment value count only where they look like a path. No list of interpreters.
fn reads_open_folder(command: &[String], environment: &BTreeMap<String, String>) -> bool {
    // A full path or an address is the same in every folder.
    let fixed = |w: &str| Path::new(w).is_absolute() || w.contains("://");
    let path_shaped = |w: &str| {
        let w = w.trim_matches(['"', '\'', ';', '(', ')']);
        let w = w.split_once('=').map_or(w, |(_, v)| v);
        !fixed(w)
            && (w.contains('/')
                || w.starts_with('.')
                || w.rsplit_once('.').is_some_and(|(stem, ext)| {
                    !stem.is_empty()
                        && (1..=5).contains(&ext.len())
                        && ext.chars().all(|c| c.is_ascii_alphabetic())
                }))
    };
    let Some((program, args)) = command.split_first() else {
        return false;
    };
    (program.contains('/') && !Path::new(program).is_absolute())
        || args.iter().any(|w| {
            if w.contains(char::is_whitespace) {
                return w.split_whitespace().any(path_shaped);
            }
            let w = match w.split_once('=') {
                Some((_, value)) => value,
                None if w.starts_with('-') => return path_shaped(w),
                None => w,
            };
            !(w.is_empty() || fixed(w) || w.chars().all(|c| c.is_ascii_digit()))
        })
        || environment.values().any(|v| path_shaped(v))
}

impl StoredApproval {
    /// The approval as a listing prints it (T109-001). The file keeps the command to say what
    /// changed; an older version kept the summary in clear too.
    pub fn shown(&self) -> Self {
        let mut shown = self.clone();
        if matches!(self.kind, TrustKind::Mcp | TrustKind::Lsp) {
            let words: Vec<String> = self.summary.split(' ').map(str::to_owned).collect();
            shown.summary = match self.fields.url {
                Some(_) => hae_protocol::text::hide_server_url(&self.summary),
                None => hae_protocol::text::hide_args(&words).join(" "),
            };
            let summary = Some(shown.summary.clone());
            shown.fields.command = summary.clone().filter(|_| self.fields.command.is_some());
            shown.fields.url = summary.filter(|_| self.fields.url.is_some());
        }
        shown
    }
}

/// `<state_dir>/trust`: the directory the protected-edit rule covers.
pub fn store_root(state_dir: &Path) -> PathBuf {
    state_dir.join("trust")
}

/// What a team store's `project` field holds before the team hash (a canonical project root is
/// absolute, so the two never meet).
const TEAM_PREFIX: &str = "team:";

/// `<state_dir>/trust/team/<team hash>`: the `team_key` approvals of one team (audit F15).
pub fn team_store_dir(state_dir: &Path, team_hash: &str) -> PathBuf {
    store_root(state_dir).join("team").join(team_hash)
}

/// What the user store's `project` field holds (T54B): never a canonical root, never a team's.
const USER_PROJECT: &str = "user:";

/// `<state_dir>/trust/user`: the approvals of the MCP servers of `<config_dir>/mcp.json` (T54B),
/// one per person, not per project.
pub fn user_store_dir(state_dir: &Path) -> PathBuf {
    store_root(state_dir).join("user")
}

/// `<state_dir>/trust` for this process's state directory, if there is one.
pub fn default_store_root() -> Option<PathBuf> {
    hae_config::state_dir().map(|d| store_root(&d))
}

/// The file name of an approval: `<kind>.<id sanitised to [A-Za-z0-9_-]>.json`.
pub fn entry_name(kind: TrustKind, id: &str) -> String {
    let id: String = id
        .chars()
        .map(|c| match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '_' | '-' => c,
            _ => '_',
        })
        .collect();
    format!("{}.{id}.json", kind.as_str())
}

/// T109-001: `item` as a person, a log or a page may see it: the secrets written in the command,
/// the environment and the URL of a server as `***`. Only for showing: the hash, the stored
/// fields and what starts are the item's own.
pub fn without_secrets(item: &TrustItem) -> TrustItem {
    use hae_protocol::text::{hide_args, hide_env, hide_server_url};
    let env = |vars: &mut BTreeMap<String, String>| {
        for (name, value) in vars {
            *value = hide_env(name, value);
        }
    };
    let mut item = item.clone();
    match &mut item.definition {
        TrustDefinition::Mcp {
            server:
                McpTrust::Local {
                    command,
                    environment,
                    ..
                },
        } => {
            *command = hide_args(command);
            env(environment);
        }
        TrustDefinition::Mcp {
            server: McpTrust::Remote { url, .. },
        } => *url = hide_server_url(url),
        TrustDefinition::Lsp {
            command,
            env: vars,
            initialization,
            ..
        } => {
            *command = hide_args(command);
            env(vars);
            if let Some(options) = initialization {
                hae_protocol::text::hide_json(options, false);
            }
        }
        _ => {}
    }
    item
}

/// The one-line summary of `item` for the list.
fn summary(item: &TrustItem) -> String {
    let fields = ApprovalFields::of(&without_secrets(item));
    let text = fields.url.or(fields.command).unwrap_or_default();
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(200)
        .collect();
    line
}

/// The remembered approvals of one project, read once.
#[derive(Debug, Default)]
pub struct TrustStore {
    /// `<state_dir>/trust/<sha256 of the canonical project root>`; `None` without a state
    /// directory or a canonical project root (nothing is approved, nothing can be written).
    dir: Option<PathBuf>,
    project: String,
    approvals: BTreeMap<(TrustKind, String), StoredApproval>,
    /// Store files that were not honoured, and why.
    pub problems: Vec<String>,
}

impl TrustStore {
    /// Read the approvals of `project_root` under `state_dir`. The only read: later files on disk
    /// are not seen by this store (§4.4 rule 1).
    pub fn open(state_dir: Option<&Path>, project_root: &Path) -> Self {
        let mut store = Self::default();
        let (Some(state), Ok(project)) = (state_dir, project_root.canonicalize()) else {
            return store;
        };
        store.project = project.to_string_lossy().into_owned();
        let dir = store_root(state).join(sha256_hex(store.project.as_bytes()));
        store.read(&dir);
        store.dir = Some(dir);
        store
    }

    /// The approvals of team `team_hash` (`team_key` items, docs/design/KNOWLEDGE-CORE-2.md
    /// §8.3 e, audit F15): `<state_dir>/trust/team/<team hash>/`, one approval per person per
    /// team, not per project. Only `team_key` items are honoured or written here, and a project
    /// store never honours or writes one.
    pub fn team(state_dir: Option<&Path>, team_hash: &str) -> Self {
        let mut store = Self::default();
        let valid = team_hash.len() == 16 && team_hash.chars().all(|c| c.is_ascii_hexdigit());
        let (Some(state), true) = (state_dir, valid) else {
            return store;
        };
        store.project = format!("{TEAM_PREFIX}{team_hash}");
        let dir = team_store_dir(state, team_hash);
        store.read(&dir);
        store.dir = Some(dir);
        store
    }

    /// The approvals of the servers in the person's `mcp.json` (T54B): `<state_dir>/trust/user/`.
    /// Only `mcp` items are honoured or written here.
    pub fn user(state_dir: Option<&Path>) -> Self {
        let mut store = Self::default();
        let Some(state) = state_dir else {
            return store;
        };
        store.project = USER_PROJECT.to_owned();
        let dir = user_store_dir(state);
        store.read(&dir);
        store.dir = Some(dir);
        store
    }

    /// A team store (`TrustStore::team`), as opposed to a project's.
    fn is_team(&self) -> bool {
        self.project.starts_with(TEAM_PREFIX)
    }

    /// The user store (`TrustStore::user`).
    fn is_user(&self) -> bool {
        self.project == USER_PROJECT
    }

    fn read(&mut self, dir: &Path) {
        if !dir.exists() {
            return;
        }
        // Whoever can write `trust/` can replace this project's directory too.
        for checked in [dir.parent(), Some(dir)].into_iter().flatten() {
            if let Some(why) = loose(checked) {
                self.problems
                    .push(format!("{}: ignored: {why}", checked.display()));
                return;
            }
        }
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) => {
                self.problems
                    .push(format!("{}: not read: {e}", dir.display()));
                return;
            }
        };
        let mut names: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        names.sort();
        for path in names {
            match self.entry(&path) {
                Ok(approval) => {
                    self.approvals
                        .insert((approval.kind, approval.id.clone()), approval);
                }
                Err(why) => self
                    .problems
                    .push(format!("{}: ignored: {why}", path.display())),
            }
        }
    }

    /// One store file, checked: a regular file, not writable by others, well formed, for this
    /// project, under its own name.
    fn entry(&self, path: &Path) -> Result<StoredApproval, String> {
        let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if !meta.file_type().is_file() {
            return Err("not a regular file".into());
        }
        if meta.len() > MAX_ENTRY {
            return Err("too large".into());
        }
        if let Some(why) = loose(path) {
            return Err(why);
        }
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let approval: StoredApproval = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if approval.v != TRUST_STORE_VERSION {
            return Err(format!("format version {}", approval.v));
        }
        if approval.project != self.project {
            return Err(format!(
                "approved for another project ({})",
                approval.project
            ));
        }
        if !std::iter::once(&approval.hash)
            .chain(&approval.elsewhere)
            .all(|h| is_hex_hash(h))
        {
            return Err("malformed hash".into());
        }
        if (approval.kind == TrustKind::TeamKey) != self.is_team() {
            return Err("a team key belongs in trust/team/<team hash>/ only".into());
        }
        if self.is_user() && approval.kind != TrustKind::Mcp {
            return Err("trust/user/ holds MCP servers only".into());
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        if name.as_deref() != Some(entry_name(approval.kind, &approval.id).as_str()) {
            return Err("file name does not match its kind and id".into());
        }
        Ok(approval)
    }

    /// The store directory of this project, if there is one.
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// The canonical project root the store is keyed by.
    pub fn project(&self) -> &str {
        &self.project
    }

    /// Every remembered approval, by kind then id.
    pub fn approvals(&self) -> impl Iterator<Item = &StoredApproval> {
        self.approvals.values()
    }

    /// The stored approval of an item, whatever its hash.
    pub fn get(&self, kind: TrustKind, id: &str) -> Option<&StoredApproval> {
        self.approvals.get(&(kind, id.to_owned()))
    }

    /// `item` as it is now has a remembered approval: same kind, id and hash.
    pub fn approves(&self, item: &TrustItem) -> bool {
        self.get(item.kind(), &item.id)
            .is_some_and(|a| a.holds(&item_hash(item)))
    }

    /// "Approve and remember": write `item`'s approval (tmp + rename, 0600) and honour it in
    /// this process. Only the user's own decision at the screen calls this.
    pub fn remember(&mut self, item: &TrustItem) -> std::io::Result<StoredApproval> {
        self.remember_as(item, item)
    }

    /// [`TrustStore::remember`] of `item`'s hash, its summary and fields taken from `shown` (the
    /// item as written, T44-014): the store holds no value a substitution read.
    pub fn remember_as(
        &mut self,
        item: &TrustItem,
        shown: &TrustItem,
    ) -> std::io::Result<StoredApproval> {
        let dir = self.dir.clone().ok_or_else(no_store)?;
        if (item.kind() == TrustKind::TeamKey) != self.is_team() {
            return Err(std::io::Error::other(
                "a team key is remembered per team (TrustStore::team), nothing else is",
            ));
        }
        if self.is_user() && item.kind() != TrustKind::Mcp {
            return Err(std::io::Error::other(
                "the user store remembers MCP servers only",
            ));
        }
        let hash = item_hash(item);
        let definition = (self.is_user() && item.cwd_resolved.is_some()).then(|| {
            item_hash(&TrustItem {
                cwd_resolved: None,
                files: BTreeMap::new(),
                ..item.clone()
            })
        });
        let mut elsewhere = Vec::new();
        if let Some(old) = self.get(item.kind(), &item.id)
            && definition.is_some()
            && old.definition == definition
        {
            elsewhere = (old.elsewhere.iter())
                .chain([&old.hash])
                .filter(|h| **h != hash)
                .cloned()
                .collect();
            elsewhere.drain(..elsewhere.len().saturating_sub(MAX_ELSEWHERE));
        }
        let approval = StoredApproval {
            definition,
            elsewhere,
            v: TRUST_STORE_VERSION,
            project: self.project.clone(),
            kind: item.kind(),
            id: item.id.clone(),
            hash,
            approved_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            summary: summary(shown),
            fields: ApprovalFields::of(shown),
        };
        if self.is_team() {
            // `trust/` itself, then `trust/team/`.
            private_dir(dir.parent().and_then(Path::parent).ok_or_else(no_store)?)?;
        }
        private_dir(dir.parent().ok_or_else(no_store)?)?;
        private_dir(&dir)?;
        let name = entry_name(approval.kind, &approval.id);
        let path = dir.join(&name);
        let tmp = dir.join(format!("{name}.tmp"));
        // `create_new` never follows a link planted at the temporary name.
        match std::fs::remove_file(&tmp) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let written = (|| {
            let mut file = options.open(&tmp)?;
            file.write_all(serde_json::to_string_pretty(&approval)?.as_bytes())?;
            file.sync_all()?;
            std::fs::rename(&tmp, &path)
        })();
        if let Err(e) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        self.approvals
            .insert((approval.kind, approval.id.clone()), approval.clone());
        Ok(approval)
    }

    /// "Forget": delete the stored approval of `kind`/`id`. True when one was stored.
    /// This store honours an approval of `kind`/`id` whose file another process removed (a
    /// Forget elsewhere). Only ever drops: a file written later is still not read (§4.4 rule 1).
    pub fn forgotten(&self, kind: TrustKind, id: &str) -> bool {
        match &self.dir {
            Some(dir) => self.get(kind, id).is_some() && !dir.join(entry_name(kind, id)).exists(),
            None => false,
        }
    }

    pub fn forget(&mut self, kind: TrustKind, id: &str) -> std::io::Result<bool> {
        let dir = self.dir.clone().ok_or_else(no_store)?;
        let known = self.approvals.remove(&(kind, id.to_owned())).is_some();
        match std::fs::remove_file(dir.join(entry_name(kind, id))) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(known),
            Err(e) => Err(e),
        }
    }
}

fn no_store() -> std::io::Error {
    std::io::Error::other("no trust store: no state directory or project root")
}

/// Create `dir` if needed and set it to 0700.
fn private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Why `path` cannot be trusted as written only by this user: writable by group or others.
fn loose(path: &Path) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::symlink_metadata(path).ok()?;
        (meta.mode() & 0o022 != 0).then(|| {
            format!(
                "writable by group or others (mode {:o})",
                meta.mode() & 0o777
            )
        })
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_sorts_keys_at_every_depth() {
        let a = serde_json::json!({"b": 1, "a": {"y": [1, {"d": 2, "c": 3}], "x": null}});
        let mut out = String::new();
        canonical(&a, &mut out);
        assert_eq!(out, r#"{"a":{"x":null,"y":[1,{"c":3,"d":2}]},"b":1}"#);
    }

    #[test]
    fn shell_substitutions_are_read_as_written() {
        assert_eq!(
            shell_substitutions("a !`git log $ARGUMENTS` b !`ls` !`open"),
            ["git log $ARGUMENTS", "ls"]
        );
    }

    #[test]
    fn entry_names_keep_only_safe_characters() {
        assert_eq!(entry_name(TrustKind::Mcp, "../x y"), "mcp.___x_y.json");
        assert_eq!(
            entry_name(TrustKind::Verify, "verify.command"),
            "verify.verify_command.json"
        );
    }
}
