//! The engine's trust state (docs/design/TRUST-WITHOUT-CODE.md §4.1, §4.5, TR2): every
//! project-supplied item is `approved`, `pending` or `rejected` for its current definition hash.
//! Nothing asks: an item that is not approved does not run and is announced once per hash with
//! `AgentEvent::TrustPending`. Only `Op::TrustDecide` (a person at a trust screen) approves, and
//! only for the hash the engine recomputes from the live definition at that moment; every start
//! and run checks the hash again. A rule in a non-project layer decides first, as before.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use hae_protocol::{
    AgentEvent, PermissionRequest, TrustDecision, TrustEntry, TrustItem, TrustKind, TrustStatus,
    keys,
};
use hae_tools::PermissionAsk;
use tokio::sync::mpsc;

use crate::permission::{MAX_TRUST_ASK, PermissionManager};
use crate::trust_store::{
    ApprovalFields, Role, TrustStore, WrittenForm, content_not_bound, entry_key, env_role,
    item_hash, without_secrets,
};

/// One item as the engine builds it now: what the hash covers, and today's ask (its permission
/// key and patterns decide the non-project rules; its metadata is what the dialog shows).
#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    pub item: TrustItem,
    pub ask: PermissionAsk,
}

impl Candidate {
    /// `ask` with the item's bound files in its metadata (`files`), as the dialog shows them.
    pub fn new(item: TrustItem, mut ask: PermissionAsk) -> Self {
        if let Some(meta) = ask.metadata.as_object_mut() {
            meta.remove("files");
            if !item.files.is_empty() {
                meta.insert("files".into(), serde_json::json!(item.files));
            }
        }
        Self { item, ask }
    }
}

/// What may happen to an item now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    /// Approved for this definition: by a non-project rule, this session, or the store.
    Approved,
    /// Not approved for this definition; announced, does not run.
    Pending,
    /// Rejected at the screen this session; does not run, not announced again.
    Rejected,
    /// A rule denies it, or it is too large to show: never runs this session.
    Denied,
}

#[derive(Debug, Default)]
struct Entry {
    /// The hash approved this session, with its summary fields (for "changed since").
    session: Option<(String, ApprovalFields)>,
    rejected: bool,
    /// The file whose allowed edit dropped the approval: the store no longer counts this session.
    revoked: Option<String>,
    /// The hash last announced as pending, with its fields.
    announced: Option<(String, ApprovalFields)>,
    /// The canonical files of the item while it is approved: an edit of one asks (§4.5).
    bound: BTreeSet<String>,
    /// The last decision of [`TrustState::check`].
    last: Option<Status>,
    /// Approved by a non-project rule: an edit of its files needs no ask (the rule answers it,
    /// as it answered the item), though it still stops a running server.
    rule: bool,
    /// What the screen lists (TR3): the item as shown, its hash and status; the last `changed`;
    /// the order it was first seen in.
    listed: Option<Listed>,
    changed: Vec<String>,
    seq: u64,
    /// The item as last checked (unredacted): [`TrustState::withdraw`] re-checks it.
    candidate: Option<Candidate>,
}

/// `(kind, id, hash, status)` of one published item.
type Published = (TrustKind, String, String, Option<TrustStatus>);

#[derive(Debug, Clone)]
struct Listed {
    shown: Shown,
    hash: String,
    /// `None`: a rule denies it; not listed.
    status: Option<TrustStatus>,
    content_not_bound: bool,
}

pub(crate) struct TrustState {
    /// The default rules plus the non-project `permission` (`Engine::trust`): an `allow` there
    /// approves, a `deny` denies, as before TR2.
    rules: Arc<PermissionManager>,
    /// Read once, at engine start (§4.4 rule 1).
    store: Mutex<TrustStore>,
    /// TK4 (KNOWLEDGE-CORE-2.md §8.3 e, audit F15): the team's approvals (`team_key` items only),
    /// `TrustStore::team`; an empty store until the engine opens a team.
    team: Mutex<TrustStore>,
    /// T54B: the approvals of the person's `mcp.json` servers (`TrustStore::user`), and their
    /// names: an `mcp` item of one of them is remembered there, not in the project's store.
    user: Mutex<TrustStore>,
    user_mcp: Mutex<std::collections::BTreeSet<String>>,
    events: mpsc::Sender<AgentEvent>,
    session_id: String,
    entries: Mutex<BTreeMap<(TrustKind, String), Entry>>,
    /// The `(kind, id, hash, status)` list last published as `AgentEvent::TrustState`.
    published: Mutex<Vec<Published>>,
    /// Project plugins (TR5): one trust item each, covering every item they contribute.
    plugins: Mutex<BTreeMap<String, PluginSet>>,
    /// Which plugin an item belongs to: its check is the plugin's.
    members: Mutex<BTreeMap<(TrustKind, String), String>>,
    /// T44-014: how a value a substitution read is shown (as written).
    written: WrittenForm,
}

/// An item and its dialog request as they may leave the engine: every string a substitution
/// produced as written (`{file:.env}`, `{env:NAME}`), never the value it read (T44-014). Built
/// only by [`TrustState::shown`]; every event that carries a trust item takes one.
#[derive(Debug, Clone)]
struct Shown {
    item: TrustItem,
    request: PermissionRequest,
}

/// A project plugin as one trust item (§4.8): its manifest, and the last item seen of every
/// member (each member's own check puts its live item here first).
#[derive(Debug, Clone)]
struct PluginSet {
    version: Option<String>,
    manifest: std::path::PathBuf,
    source: String,
    items: BTreeMap<(TrustKind, String), TrustItem>,
}

/// How an item is named in messages (`hook fmt`).
pub(crate) fn label(kind: TrustKind, id: &str) -> String {
    match kind {
        TrustKind::Mcp => format!("MCP server {id}"),
        TrustKind::Lsp => format!("LSP server {id}"),
        TrustKind::Command => format!("command /{id}"),
        TrustKind::Verify => id.to_owned(),
        kind => format!("{} {id}", kind.as_str()),
    }
}

/// The key of `kind`/`id`'s answer in [`PermissionManager::trust_answered`].
fn answer_key(kind: TrustKind, id: &str) -> String {
    format!("{}\0{id}", kind.as_str())
}

impl TrustState {
    pub fn new(
        rules: Arc<PermissionManager>,
        store: TrustStore,
        events: mpsc::Sender<AgentEvent>,
        session_id: String,
        written: WrittenForm,
    ) -> Self {
        Self {
            rules,
            store: Mutex::new(store),
            team: Mutex::default(),
            user: Mutex::default(),
            user_mcp: Mutex::default(),
            events,
            session_id,
            entries: Mutex::default(),
            published: Mutex::default(),
            plugins: Mutex::default(),
            members: Mutex::default(),
            written,
        }
    }

    /// The config entries `item` is built from: its own, or each member's of a plugin.
    fn entries_of(&self, item: &TrustItem) -> Vec<String> {
        if item.kind() != TrustKind::Plugin {
            return entry_key(item.kind(), &item.id).into_iter().collect();
        }
        lock(&self.members)
            .iter()
            .filter(|(_, plugin)| **plugin == item.id)
            .filter_map(|((kind, id), _)| entry_key(*kind, id))
            .collect()
    }

    /// `item` as every screen shows it and the store keeps it: each field in its role
    /// ([`Role`], T44-014, T44-016). Every field is named here, so a new one needs a role before
    /// it compiles; the files a field that runs read are added to `files`.
    fn written_item(&self, item: &TrustItem) -> TrustItem {
        use Role::Runs;
        use hae_protocol::{McpLimits, McpOAuthTrust, McpTrust, TrustDefinition as D};
        let entries = self.entries_of(item);
        let mut s = self.written.shower(&entries);
        let TrustItem {
            id,
            sources,
            env_reads,
            files,
            cwd_resolved,
            definition,
        } = item;
        let limits = |s: &mut crate::trust_store::Shower<'_>, l: &McpLimits| {
            let McpLimits {
                include,
                exclude,
                max_output_chars,
                required,
                oauth:
                    McpOAuthTrust {
                        client_id,
                        client_metadata_url,
                        callback_port,
                        scope,
                    },
            } = l;
            McpLimits {
                include: s.list(Runs, include),
                exclude: s.list(Runs, exclude),
                max_output_chars: *max_output_chars,
                required: *required,
                oauth: McpOAuthTrust {
                    client_id: s.opt(Runs, client_id.as_ref()),
                    client_metadata_url: s.opt(Runs, client_metadata_url.as_ref()),
                    callback_port: *callback_port,
                    scope: s.opt(Runs, scope.as_ref()),
                },
            }
        };
        let definition = match definition {
            D::Mcp {
                server:
                    McpTrust::Local {
                        command,
                        cwd,
                        environment,
                        timeout_ms,
                        enabled,
                        limits: l,
                    },
            } => D::Mcp {
                server: McpTrust::Local {
                    command: s.argv(Runs, command),
                    cwd: s.opt(Runs, cwd.as_ref()),
                    environment: s.map(env_role, environment),
                    timeout_ms: *timeout_ms,
                    enabled: *enabled,
                    limits: limits(&mut s, l),
                },
            },
            D::Mcp {
                server:
                    McpTrust::Remote {
                        url,
                        header_names,
                        headers_hash,
                        timeout_ms,
                        enabled,
                        limits: l,
                    },
            } => D::Mcp {
                server: McpTrust::Remote {
                    url: s.text(Runs, url, ""),
                    header_names: s.list(Runs, header_names),
                    // Header values are secrets: only this hash of them is on the item.
                    headers_hash: headers_hash.clone(),
                    timeout_ms: *timeout_ms,
                    enabled: *enabled,
                    limits: limits(&mut s, l),
                },
            },
            D::Hook {
                event,
                tools,
                command,
                timeout_ms,
                enabled,
            } => D::Hook {
                event: s.text(Runs, event, ""),
                tools: tools.as_deref().map(|t| s.list(Runs, t)),
                command: s.text(Runs, command, ""),
                timeout_ms: *timeout_ms,
                enabled: *enabled,
            },
            D::Lsp {
                command,
                env,
                extensions,
                initialization,
                enabled,
            } => D::Lsp {
                command: s.argv(Runs, command),
                env: s.map(env_role, env),
                extensions: extensions.as_deref().map(|e| s.list(Runs, e)),
                initialization: initialization.clone().map(|mut v| {
                    s.json(Runs, &mut v, "");
                    v
                }),
                enabled: *enabled,
            },
            D::Verify {
                command,
                timeout_ms,
            } => D::Verify {
                command: s.text(Runs, command, ""),
                timeout_ms: *timeout_ms,
            },
            D::Command {
                template,
                shell: _,
                agent,
            } => {
                // Its `` !`…` `` parts are read from the template as shown.
                let template = s.text(Runs, template, "");
                D::Command {
                    shell: crate::trust_store::shell_substitutions(&template),
                    template,
                    agent: s.opt(Runs, agent.as_ref()),
                }
            }
            D::Plugin {
                name,
                version,
                manifest_hash,
                items,
            } => D::Plugin {
                name: s.text(Runs, name, ""),
                version: s.opt(Runs, version.as_ref()),
                manifest_hash: manifest_hash.clone(),
                items: items.clone(),
            },
            D::Skill {
                source,
                content_hash,
                trust_level,
            } => D::Skill {
                source: s.text(Runs, source, ""),
                content_hash: content_hash.clone(),
                trust_level: trust_level.clone(),
            },
            D::TeamKey {
                account,
                key_fingerprint,
            } => D::TeamKey {
                account: account.clone(),
                key_fingerprint: key_fingerprint.clone(),
            },
        };
        let mut files = files.clone();
        files.extend(std::mem::take(&mut s.read));
        TrustItem {
            id: id.clone(),
            sources: sources.clone(),
            env_reads: env_reads.clone(),
            files,
            cwd_resolved: s.opt(Runs, cwd_resolved.as_ref()),
            definition,
        }
    }

    /// The dialog fields `item` defines, from the item as shown (`written_item`), and the
    /// patterns that name it; the rest of an ask's metadata is not a field of the item.
    fn item_fields(
        item: &TrustItem,
    ) -> (
        serde_json::Map<String, serde_json::Value>,
        Option<Vec<String>>,
    ) {
        use hae_protocol::{McpTrust, TrustDefinition as D};
        use serde_json::json;
        let (fields, patterns) = match &item.definition {
            D::Mcp {
                server:
                    McpTrust::Local {
                        command,
                        cwd,
                        environment,
                        ..
                    },
            } => (
                json!({"command": command, "cwd": cwd, "environment": environment}),
                None,
            ),
            D::Mcp {
                server: McpTrust::Remote { url, .. },
            } => (json!({"url": url}), None),
            D::Hook {
                event,
                tools,
                command,
                ..
            } => {
                let mut fields = json!({"event": event, "command": command});
                if let Some(tools) = tools {
                    fields["tools"] = json!(tools);
                }
                (fields, Some(vec![command.clone()]))
            }
            D::Lsp {
                command,
                env,
                extensions,
                initialization,
                ..
            } => (
                json!({"command": command, "env": env, "extensions": extensions,
                    "initialization": initialization}),
                Some(vec![command.join(" ")]),
            ),
            D::Verify { command, .. } => (json!({"command": command}), Some(vec![command.clone()])),
            D::Command { shell, .. } => (json!({}), Some(shell.clone())),
            D::Plugin { .. } | D::Skill { .. } | D::TeamKey { .. } => (json!({}), None),
        };
        let mut fields = match fields {
            serde_json::Value::Object(map) => map,
            _ => unreachable!("an object"),
        };
        if !item.files.is_empty() {
            fields.insert("files".into(), json!(item.files));
        }
        (fields, patterns)
    }

    /// The team's approvals store (`TrustStore::team`): `team_key` items are remembered there,
    /// one approval per person per team, never in a project's store.
    pub fn set_team(&self, store: TrustStore) {
        *lock(&self.team) = store;
    }

    /// T54B: the user store and the `mcp.json` server names it decides.
    pub fn set_user(&self, store: TrustStore, names: std::collections::BTreeSet<String>) {
        *lock(&self.user) = store;
        *lock(&self.user_mcp) = names;
    }

    fn store_of(&self, kind: TrustKind, id: &str) -> &Mutex<TrustStore> {
        if kind == TrustKind::TeamKey {
            &self.team
        } else if kind == TrustKind::Mcp && lock(&self.user_mcp).contains(id) {
            &self.user
        } else {
            &self.store
        }
    }

    /// Decide `candidate` as it is now (at start and again before every run): the run-time
    /// re-check of the hash. Announces it when it becomes pending for a new hash.
    pub async fn check(&self, candidate: &Candidate) -> Status {
        let key = (candidate.item.kind(), candidate.item.id.clone());
        let plugin = lock(&self.members).get(&key).cloned();
        let Some(plugin) = plugin else {
            return self.check_one(candidate).await;
        };
        // TR5: the item is approved exactly when its plugin is, for the plugin's hash over the
        // manifest and every member as it is now (this member's live item included).
        if let Some(set) = lock(&self.plugins).get_mut(&plugin) {
            set.items.insert(key.clone(), candidate.item.clone());
        }
        let status = match self.plugin_candidate(&plugin) {
            Some(set) => self.check_one(&set).await,
            None => Status::Denied,
        };
        let bound: BTreeSet<String> = candidate
            .item
            .files
            .keys()
            .filter(|p| !p.is_empty())
            .cloned()
            .collect();
        let mut entries = lock(&self.entries);
        let entry = entries.entry(key).or_default();
        entry.bound = if status == Status::Approved {
            bound
        } else {
            BTreeSet::new()
        };
        status
    }

    /// Register project plugin `name` (TR5): its manifest and every item it contributes, each
    /// of which is decided by the plugin from now on.
    pub fn register_plugin(
        &self,
        name: &str,
        version: Option<String>,
        manifest: std::path::PathBuf,
        source: String,
        items: Vec<TrustItem>,
    ) {
        let mut members = lock(&self.members);
        for item in &items {
            members.insert((item.kind(), item.id.clone()), name.to_owned());
        }
        lock(&self.plugins).insert(
            name.to_owned(),
            PluginSet {
                version,
                manifest,
                source,
                items: items
                    .into_iter()
                    .map(|i| ((i.kind(), i.id.clone()), i))
                    .collect(),
            },
        );
    }

    /// The items plugin `name` covers.
    pub fn plugin_members(&self, name: &str) -> Vec<(TrustKind, String)> {
        lock(&self.members)
            .iter()
            .filter(|(_, p)| *p == name)
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// Plugin `name` as a trust item now: its manifest bytes read again and every member's last
    /// item. `None` for an unknown plugin or an unreadable manifest (not approvable).
    pub fn plugin_candidate(&self, name: &str) -> Option<Candidate> {
        let set = lock(&self.plugins).get(name).cloned()?;
        let manifest = std::fs::read(&set.manifest).ok()?;
        let items: Vec<TrustItem> = set.items.values().cloned().collect();
        let item = crate::trust_store::plugin_item(
            name,
            set.version.as_deref(),
            &manifest,
            &set.source,
            &items,
        );
        let listed: Vec<String> = items
            .iter()
            .map(|i| {
                let fields = ApprovalFields::of(&without_secrets(&self.written_item(i)));
                let what = fields.url.or(fields.command).unwrap_or_default();
                format!("{} {}: {what}", i.kind().as_str(), i.id)
            })
            .collect();
        let ask = PermissionAsk {
            permission: keys::PROJECT_CODE.to_owned(),
            patterns: vec![format!("plugin {name}")],
            always: vec![format!("plugin {name}")],
            metadata: serde_json::json!({
                "kind": "plugin",
                "id": name,
                "plugin_name": name,
                "version": set.version,
                "plugin_items": listed,
            }),
        };
        Some(Candidate::new(item, ask))
    }

    async fn check_one(&self, candidate: &Candidate) -> Status {
        let status = self.decide_now(candidate).await;
        let key = (candidate.item.kind(), candidate.item.id.clone());
        let hash = item_hash(&candidate.item);
        let mut shown = self.shown(candidate, None);
        let stored = lock(self.store_of(key.0, &key.1))
            .get(key.0, &key.1)
            .is_some_and(|a| a.holds(&hash));
        {
            let mut entries = lock(&self.entries);
            let next = entries.len() as u64;
            let entry = entries.entry(key).or_default();
            if entry.listed.is_none() {
                entry.seq = next;
            }
            entry.last = Some(status);
            entry.candidate = Some(candidate.clone());
            let listed = match status {
                Status::Approved if entry.rule => Some(TrustStatus::Rule),
                Status::Approved if stored && entry.revoked.is_none() => {
                    Some(TrustStatus::Remembered)
                }
                Status::Approved => Some(TrustStatus::Session),
                Status::Pending => Some(TrustStatus::Pending),
                Status::Rejected => Some(TrustStatus::Rejected),
                Status::Denied => None,
            };
            if status == Status::Pending
                && let Some(path) = entry.changed.first()
            {
                shown.request.metadata["changed"] = path.clone().into();
            }
            entry.listed = Some(Listed {
                shown,
                hash,
                status: listed,
                content_not_bound: content_not_bound(&candidate.item),
            });
        }
        self.publish().await;
        status
    }

    /// Send `AgentEvent::TrustState` when an item's hash or status changed since the last one.
    async fn publish(&self) {
        let items = {
            let entries = lock(&self.entries);
            let mut listed: Vec<_> = entries
                .values()
                .filter_map(|e| Some((e.seq, e.listed.as_ref()?, &e.changed)))
                .filter(|(_, l, _)| l.status.is_some())
                .collect();
            listed.sort_by_key(|(seq, ..)| *seq);
            let signature: Vec<_> = listed
                .iter()
                .map(|(_, l, _)| {
                    (
                        l.shown.item.kind(),
                        l.shown.item.id.clone(),
                        l.hash.clone(),
                        l.status,
                    )
                })
                .collect();
            let mut published = lock(&self.published);
            if *published == signature {
                return;
            }
            *published = signature;
            listed
                .into_iter()
                .map(|(_, l, changed)| TrustEntry {
                    item: l.shown.item.clone(),
                    hash: l.hash.clone(),
                    status: l.status.unwrap_or(TrustStatus::Pending),
                    changed: if l.status == Some(TrustStatus::Pending) {
                        changed.clone()
                    } else {
                        Vec::new()
                    },
                    content_not_bound: l.content_not_bound,
                    request: l.shown.request.clone(),
                })
                .collect()
        };
        let _ = self.events.send(AgentEvent::TrustState { items }).await;
    }

    /// The ids of `kind` whose last check left them pending, in order.
    pub fn pending(&self, kind: TrustKind) -> Vec<String> {
        lock(&self.entries)
            .iter()
            .filter(|((k, _), e)| *k == kind && e.last == Some(Status::Pending))
            .map(|((_, id), _)| id.clone())
            .collect()
    }

    async fn decide_now(&self, candidate: &Candidate) -> Status {
        let ask = &candidate.ask;
        let shown = serde_json::to_string(&ask.metadata).map_or(0, |m| m.len())
            + ask.patterns.iter().map(String::len).sum::<usize>();
        // Too much to show and read: refused, not offered (T30-003).
        if shown > MAX_TRUST_ASK {
            let key = (candidate.item.kind(), candidate.item.id.clone());
            let first = lock(&self.entries).get(&key).is_none_or(|e| !e.rejected);
            if first {
                lock(&self.entries).entry(key).or_default().rejected = true;
                let message = format!(
                    "{}: refused, its definition is longer than {MAX_TRUST_ASK} bytes",
                    label(candidate.item.kind(), &candidate.item.id).escape_debug()
                );
                let _ = self.events.send(AgentEvent::Error { message }).await;
            }
            return Status::Denied;
        }
        let item = &candidate.item;
        let bound: BTreeSet<String> = item
            .files
            .keys()
            .filter(|p| !p.is_empty())
            .cloned()
            .collect();
        match self.rules.rules_allow(ask) {
            Err(_) => return Status::Denied,
            Ok(true) => {
                let mut entries = lock(&self.entries);
                let entry = entries.entry((item.kind(), item.id.clone())).or_default();
                entry.bound = bound;
                entry.rule = true;
                return Status::Approved;
            }
            Ok(false) => {}
        }
        let hash = item_hash(item);
        let fields = ApprovalFields::of(&self.written_item(item));
        let changed = {
            let store = lock(self.store_of(item.kind(), &item.id));
            let mut entries = lock(&self.entries);
            let entry = entries.entry((item.kind(), item.id.clone())).or_default();
            if self
                .rules
                .was_taken_back(&answer_key(item.kind(), &item.id))
            {
                // `/permissions revoke`: asked again, as an item never approved.
                entry.session = None;
                entry.announced = None;
            }
            if entry.rejected {
                return Status::Rejected;
            }
            let approved = entry.session.as_ref().is_some_and(|(h, _)| *h == hash)
                || (entry.revoked.is_none() && store.approves(item));
            if approved {
                entry.bound = bound;
                return Status::Approved;
            }
            entry.bound.clear();
            if entry.announced.as_ref().is_some_and(|(h, _)| *h == hash) {
                return Status::Pending;
            }
            entry.announced = Some((hash.clone(), fields.clone()));
            let before = entry
                .session
                .as_ref()
                .map(|(_, f)| f.clone())
                .or_else(|| store.get(item.kind(), &item.id).map(|a| a.fields.clone()));
            let mut changed: Vec<String> = entry.revoked.iter().cloned().collect();
            if let Some(before) = before {
                changed.extend(before.changed(&fields));
                if changed.is_empty() {
                    changed.push("definition".to_owned());
                }
            }
            changed.dedup();
            entry.changed.clone_from(&changed);
            changed
        };
        self.announce(candidate, hash, changed).await;
        Status::Pending
    }

    /// The item and its dialog request as a screen or `hae run` may show them: the one
    /// place they are built. The item's fields come from `written_item` (each in its role), the
    /// secrets written in a server's definition hidden (T109-001); the
    /// rest of the ask is shown as a secret would be, so nothing else leaves resolved.
    fn shown(&self, candidate: &Candidate, changed: Option<&str>) -> Shown {
        let item = without_secrets(&self.written_item(&candidate.item));
        let entries = self.entries_of(&candidate.item);
        let ask = &candidate.ask;
        let mut metadata = ask.metadata.clone();
        // A plugin's members are listed from their items as shown (`plugin_candidate`), each in its role.
        let members = metadata
            .as_object_mut()
            .and_then(|m| m.remove("plugin_items"));
        let mut asked = serde_json::json!([metadata, ask.patterns, ask.always]);
        self.written.show(&mut asked, &entries);
        let [mut metadata, patterns, always] = match asked {
            serde_json::Value::Array(parts) => <[serde_json::Value; 3]>::try_from(parts)
                .unwrap_or_else(|_| unreachable!("three parts in, three out")),
            _ => unreachable!("an array in, an array out"),
        };
        let strings =
            |v: serde_json::Value| serde_json::from_value::<Vec<String>>(v).unwrap_or_default();
        let (fields, named) = Self::item_fields(&item);
        let (patterns, always) = match named {
            Some(named) => (named.clone(), named),
            None => (strings(patterns), strings(always)),
        };
        if let Some(meta) = metadata.as_object_mut() {
            meta.extend(fields);
            if let Some(members) = members {
                meta.insert("plugin_items".into(), members);
            }
        }
        if let Some(path) = changed {
            metadata["changed"] = path.into();
        }
        let request = PermissionRequest {
            id: format!("trust:{}:{}", item.kind().as_str(), item.id),
            session_id: self.session_id.clone(),
            tool_call_id: None,
            permission: ask.permission.clone(),
            patterns,
            always,
            metadata,
            child: None,
        };
        Shown { item, request }
    }

    async fn announce(&self, candidate: &Candidate, hash: String, changed: Vec<String>) {
        let item = &candidate.item;
        let Shown {
            item: shown,
            request,
        } = self.shown(candidate, changed.first().map(String::as_str));
        let event = AgentEvent::TrustPending {
            item: Box::new(shown),
            hash,
            changed,
            content_not_bound: content_not_bound(item),
            request: Box::new(request),
        };
        let _ = self.events.send(event).await;
    }

    /// `Op::TrustDecide`: `live` is the item built from the definition and the files now; a
    /// hash other than the one the screen showed refuses the decision and announces the item
    /// again. True when the item is approved afterwards (the caller starts it).
    pub async fn decide(
        &self,
        kind: TrustKind,
        id: &str,
        hash: &str,
        decision: TrustDecision,
        live: Option<&Candidate>,
    ) -> bool {
        let Some(candidate) = live else {
            self.error(format!(
                "trust: no project {} named {} to decide",
                kind.as_str(),
                id.escape_debug()
            ))
            .await;
            return false;
        };
        let now = item_hash(&candidate.item);
        if now != hash {
            let fields = ApprovalFields::of(&self.written_item(&candidate.item));
            let before = lock(&self.entries)
                .get_mut(&(kind, id.to_owned()))
                .and_then(|e| e.announced.take())
                .map(|(_, f)| f);
            let changed = before.map(|b| b.changed(&fields)).unwrap_or_default();
            let what = if changed.is_empty() {
                "definition".to_owned()
            } else {
                changed.join(", ")
            };
            self.error(format!(
                "{}: changed while you were looking: {what}; not approved",
                label(kind, id).escape_debug()
            ))
            .await;
            self.check(candidate).await;
            return false;
        }
        let mut write_error = None;
        let (key, words) = (answer_key(kind, id), self.answer_words(kind, id));
        {
            let mut store = lock(self.store_of(kind, id));
            let mut entries = lock(&self.entries);
            let entry = entries.entry((kind, id.to_owned())).or_default();
            let shown = self.written_item(&candidate.item);
            let fields = ApprovalFields::of(&shown);
            match decision {
                TrustDecision::Reject => {
                    entry.rejected = true;
                    entry.session = None;
                    entry.bound.clear();
                    self.rules.trust_ended(&key);
                }
                TrustDecision::Session | TrustDecision::Remember => {
                    if decision == TrustDecision::Remember
                        && let Err(e) = store.remember_as(&candidate.item, &shown)
                    {
                        write_error = Some(e.to_string());
                    }
                    entry.session = Some((now, fields));
                    // A remembered approval is the store's: `/trust` takes it back.
                    if store.approves(&candidate.item) {
                        self.rules.trust_ended(&key);
                    } else {
                        self.rules.trust_answered(key, words);
                    }
                    entry.rejected = false;
                    entry.revoked = None;
                    entry.announced = None;
                }
                TrustDecision::Forget => {
                    if let Err(e) = store.forget(kind, id) {
                        write_error = Some(e.to_string());
                    }
                    entry.session = None;
                    entry.rejected = false;
                    entry.revoked = None;
                    entry.announced = None;
                    entry.bound.clear();
                    self.rules.trust_ended(&key);
                }
            }
        }
        if let Some(e) = write_error {
            self.error(format!(
                "{}: the trust store was not changed: {e}",
                label(kind, id).escape_debug()
            ))
            .await;
        }
        let _ = (self.events)
            .send(AgentEvent::TrustResolved {
                kind,
                id: id.to_owned(),
                decision,
            })
            .await;
        // Approved items are started by the caller after a fresh check (the run-time re-check).
        self.check(candidate).await == Status::Approved
    }

    /// How `/permissions` names `kind`/`id`: its kind and id, nothing of its content.
    fn answer_words(&self, kind: TrustKind, id: &str) -> String {
        let name = match kind {
            TrustKind::Mcp => format!("MCP server \"{id}\""),
            kind => label(kind, id),
        };
        let yours = matches!(kind, TrustKind::Skill | TrustKind::TeamKey)
            || kind == TrustKind::Mcp && lock(&self.user_mcp).contains(id);
        if yours {
            name
        } else {
            format!("{name} of this project")
        }
    }

    /// This engine honours a remembered approval of `kind`/`id` whose store file is gone: a
    /// Forget taken in another engine (T44-015).
    pub fn forgotten(&self, kind: TrustKind, id: &str) -> bool {
        lock(self.store_of(kind, id)).forgotten(kind, id)
    }

    /// Reject or Forget on arrival, also during a turn (T42-002): removing trust needs no hash
    /// re-check and does not wait for the turn to end. The caller stops the item's running
    /// servers ([`Self::plugin_members`] for a plugin). False: no item `kind`/`id` was checked.
    pub async fn withdraw(&self, kind: TrustKind, id: &str, decision: TrustDecision) -> bool {
        let mut write_error = None;
        let mut known = true;
        let candidate = 'found: {
            let mut store = lock(self.store_of(kind, id));
            let mut entries = lock(&self.entries);
            let Some(entry) = entries.get_mut(&(kind, id.to_owned())) else {
                known = false;
                break 'found None;
            };
            match decision {
                TrustDecision::Reject => entry.rejected = true,
                _ => {
                    if let Err(e) = store.forget(kind, id) {
                        write_error = Some(e.to_string());
                    }
                    entry.rejected = false;
                    entry.revoked = None;
                    entry.announced = None;
                }
            }
            entry.session = None;
            entry.bound.clear();
            self.rules.trust_ended(&answer_key(kind, id));
            entry.candidate.clone()
        };
        if !known {
            self.error(format!(
                "trust: no project {} named {} to decide",
                kind.as_str(),
                id.escape_debug()
            ))
            .await;
            return false;
        }
        if let Some(e) = write_error {
            self.error(format!(
                "{}: the trust store was not changed: {e}",
                label(kind, id).escape_debug()
            ))
            .await;
        }
        let _ = (self.events)
            .send(AgentEvent::TrustResolved {
                kind,
                id: id.to_owned(),
                decision,
            })
            .await;
        // Listed (and, after Forget, announced) again as it now stands.
        if let Some(candidate) = candidate {
            self.check_one(&candidate).await;
        }
        true
    }

    /// The approved items that bind `path` (canonical).
    pub fn bound_items(&self, path: &str) -> Vec<(TrustKind, String)> {
        lock(&self.entries)
            .iter()
            .filter(|(_, e)| e.bound.contains(path))
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// Every one of `items` is approved by a non-project rule, so an edit of its file asks
    /// nothing more.
    pub fn by_rule(&self, items: &[(TrustKind, String)]) -> bool {
        let entries = lock(&self.entries);
        items.iter().all(|k| entries.get(k).is_some_and(|e| e.rule))
    }

    /// An edit of `path` was allowed: each item loses its session approval and the store's for
    /// the rest of the session (§4.5); the stored file is left alone.
    pub fn unapprove(&self, items: &[(TrustKind, String)], path: &str) {
        // A plugin's member is approved through its plugin: the plugin loses the approval.
        let members = lock(&self.members).clone();
        let items: Vec<(TrustKind, String)> = items
            .iter()
            .flat_map(|key| {
                let plugin = members.get(key).map(|p| (TrustKind::Plugin, p.clone()));
                std::iter::once(key.clone()).chain(plugin)
            })
            .collect();
        let mut entries = lock(&self.entries);
        for key in &items {
            let entry = entries.entry(key.clone()).or_default();
            entry.session = None;
            self.rules.trust_ended(&answer_key(key.0, &key.1));
            entry.revoked = Some(path.to_owned());
            entry.announced = None;
            entry.bound.clear();
        }
    }

    async fn error(&self, message: String) {
        let _ = self.events.send(AgentEvent::Error { message }).await;
    }
}

/// The canonical spellings of `patterns` (relative to `root`): an existing file's real path, or
/// a new file's longest existing ancestor resolved and the missing names joined to it. Never
/// drops a pattern: a write into a folder not created yet still reaches the guards (T47-002).
pub(crate) fn real_paths(patterns: &[String], root: &Path) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for pattern in patterns {
        let path = root.join(pattern);
        let mut missing = Vec::new();
        let mut at = path.as_path();
        let real = loop {
            if let Ok(real) = at.canonicalize() {
                break missing
                    .iter()
                    .rev()
                    .fold(real, |p: std::path::PathBuf, n| p.join(n));
            }
            match (at.parent(), at.file_name()) {
                (Some(parent), Some(name)) => {
                    missing.push(name);
                    at = parent;
                }
                // A `..` after a missing folder, or no existing ancestor: as written.
                _ => break path.clone(),
            }
        };
        let real = real.to_string_lossy().into_owned();
        if !paths.contains(&real) {
            paths.push(real);
        }
    }
    paths
}

/// The ordinary ask before an edit of `path`, which approved `items` run (§4.5): one key, no
/// "always"; allowing it un-approves them.
pub(crate) fn bound_edit_ask(path: &str, items: &[(TrustKind, String)]) -> PermissionAsk {
    let names: Vec<String> = items.iter().map(|(k, id)| label(*k, id)).collect();
    let file = Path::new(path)
        .file_name()
        .map_or(path.to_owned(), |n| n.to_string_lossy().into_owned());
    PermissionAsk {
        permission: keys::BOUND_FILE.to_owned(),
        patterns: vec![path.to_owned()],
        always: Vec::new(),
        metadata: serde_json::json!({
            "kind": "edit",
            "file": path,
            "items": names,
            "message": format!(
                "edit of {file}: this file is run by the approved {}; allowing the edit un-approves it",
                names.join(", ")
            ),
        }),
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A lead's publishing key the team's files need (KNOWLEDGE-CORE-2.md §8.3 e; TK4): pending until
/// the person approves it once at the trust screen; its ask is the forced `team_file` one, so no
/// rule approves it.
pub(crate) fn team_key_candidate(
    team_hash: &str,
    account: &str,
    key_fingerprint: &str,
) -> Candidate {
    let item = crate::trust_store::team_key_item(team_hash, account, key_fingerprint);
    let ask = PermissionAsk {
        permission: keys::TEAM_FILE.to_owned(),
        patterns: vec![format!("team key {key_fingerprint}")],
        always: Vec::new(),
        metadata: serde_json::json!({
            "kind": "team_key",
            "id": key_fingerprint,
            "account": account,
            "message": "a lead's publishing key: once approved, this lead's signed directives and \
                        roster changes reach your sessions as text (never as permissions)",
        }),
    };
    Candidate::new(item, ask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permission::default_ruleset;
    use crate::trust_store::TrustContext;
    use hae_config::HookConfig;

    fn state(root: &Path) -> (Arc<TrustState>, mpsc::Receiver<AgentEvent>) {
        let (tx, rx) = mpsc::channel(64);
        let rules = Arc::new(PermissionManager::new(
            "s".into(),
            default_ruleset(),
            tx.clone(),
        ));
        rules.set_ruleset(default_ruleset(), root);
        let store = TrustStore::default();
        (
            Arc::new(TrustState::new(
                rules,
                store,
                tx,
                "s".into(),
                WrittenForm::default(),
            )),
            rx,
        )
    }

    fn hook(root: &Path, command: &str, source: &str) -> Candidate {
        let ctx = TrustContext {
            root: root.to_path_buf(),
            origins: [("hooks.fmt".to_owned(), (source.to_owned(), None))].into(),
            ..TrustContext::default()
        };
        let config: HookConfig =
            serde_json::from_value(serde_json::json!({"event": "pre_tool", "command": command}))
                .unwrap();
        let ask = PermissionAsk {
            permission: keys::PROJECT_CODE.into(),
            patterns: vec![command.into()],
            always: vec![command.into()],
            metadata: serde_json::json!({"kind": "hook", "id": "fmt"}),
        };
        Candidate::new(ctx.hook("fmt", &config), ask)
    }

    async fn approve(state: &TrustState, candidate: &Candidate, decision: TrustDecision) -> bool {
        let hash = item_hash(&candidate.item);
        state
            .decide(TrustKind::Hook, "fmt", &hash, decision, Some(candidate))
            .await
    }

    /// T30-002 rewritten for TR2: an approval binds the item's hash, not a pattern: a command
    /// matching it as a glob, or the same hook from another file, is pending again.
    #[tokio::test]
    async fn trust_approval_binds_to_the_exact_hash() {
        let dir = tempfile::tempdir().unwrap();
        let (state, _rx) = state(dir.path());
        let first = hook(dir.path(), "echo *", "x.jsonc");
        assert_eq!(state.check(&first).await, Status::Pending);
        assert!(approve(&state, &first, TrustDecision::Session).await);
        assert_eq!(state.check(&first).await, Status::Approved);
        for other in [
            hook(dir.path(), "echo ok; touch pwned", "x.jsonc"),
            hook(dir.path(), "echo *", "y.jsonc"),
        ] {
            assert_eq!(state.check(&other).await, Status::Pending);
        }
    }

    /// `/permissions revoke`: the item asks again at its next check, a new answer holds, and an
    /// approval that ended elsewhere leaves the list.
    #[tokio::test]
    async fn a_trust_answer_taken_back_asks_again() {
        let dir = tempfile::tempdir().unwrap();
        let (state, mut rx) = state(dir.path());
        let a = hook(dir.path(), "echo a", "x.jsonc");
        let listed = || state.rules.approved_list(&mut state.rules.last_answer());
        state.check(&a).await;
        assert!(approve(&state, &a, TrustDecision::Session).await);
        assert_eq!(listed()[0].words, "hook fmt of this project");
        while rx.try_recv().is_ok() {}
        assert!(state.rules.revoke(listed()[0].n).is_some());
        assert_eq!(state.check(&a).await, Status::Pending);
        let asked = std::iter::from_fn(|| rx.try_recv().ok())
            .any(|e| matches!(e, AgentEvent::TrustPending { .. }));
        assert!(asked && listed().is_empty());

        // taken back and answered again before any check
        assert!(approve(&state, &a, TrustDecision::Session).await);
        state.rules.revoke(listed()[0].n);
        assert!(approve(&state, &a, TrustDecision::Session).await);
        assert_eq!(state.check(&a).await, Status::Approved);
        state
            .withdraw(TrustKind::Hook, "fmt", TrustDecision::Forget)
            .await;
        assert!(listed().is_empty());
        assert!(approve(&state, &a, TrustDecision::Session).await);
        state.unapprove(&[(TrustKind::Hook, "fmt".into())], "x");
        assert!(listed().is_empty());
    }

    /// Nothing announces twice for one hash; a new hash is announced with what changed.
    #[tokio::test]
    async fn pending_is_announced_once_per_hash() {
        let dir = tempfile::tempdir().unwrap();
        let (state, mut rx) = state(dir.path());
        let a = hook(dir.path(), "echo a", "x.jsonc");
        state.check(&a).await;
        state.check(&a).await;
        let mut pending = 0;
        while let Ok(e) = rx.try_recv() {
            pending += usize::from(matches!(e, AgentEvent::TrustPending { .. }));
        }
        assert_eq!(pending, 1);
        assert!(approve(&state, &a, TrustDecision::Session).await);
        let b = hook(dir.path(), "echo b", "x.jsonc");
        assert_eq!(state.check(&b).await, Status::Pending);
        let changed = std::iter::from_fn(|| rx.try_recv().ok())
            .find_map(|e| match e {
                AgentEvent::TrustPending { changed, .. } => Some(changed),
                _ => None,
            })
            .unwrap();
        assert_eq!(changed, ["command"]);
    }

    /// T32-003, §4.5: an approved item's files are bound: the ordinary ask names it, offers no
    /// "always", and allowing the edit un-approves it (pending, the file named as the change).
    #[tokio::test]
    async fn t32_an_edit_of_a_bound_file_asks_and_drops_the_approval() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("fmt.sh"), "true").unwrap();
        let (state, mut rx) = state(&root);
        let candidate = hook(&root, "sh fmt.sh", "x.jsonc");
        assert!(
            state
                .bound_items(&root.join("fmt.sh").to_string_lossy())
                .is_empty()
        );
        state.check(&candidate).await;
        assert!(approve(&state, &candidate, TrustDecision::Session).await);
        let path = real_paths(&["fmt.sh".into()], &root).remove(0);
        assert!(
            state
                .bound_items(&real_paths(&["notes.txt".into()], &root)[0])
                .is_empty()
        );
        let items = state.bound_items(&path);
        assert_eq!(items, [(TrustKind::Hook, "fmt".to_owned())]);
        let ask = bound_edit_ask(&path, &items);
        assert_eq!(ask.permission, keys::BOUND_FILE);
        assert!(ask.always.is_empty());
        assert_eq!(ask.metadata["items"], serde_json::json!(["hook fmt"]));
        state.unapprove(&items, &path);
        while rx.try_recv().is_ok() {}
        assert_eq!(state.check(&candidate).await, Status::Pending);
        let Ok(AgentEvent::TrustPending { changed, .. }) = rx.try_recv() else {
            panic!("expected the item announced again");
        };
        assert_eq!(changed, [path]);
    }

    /// T33 (held): every spelling of a bound file the `edit`/`write` tools can be given finds the
    /// item: relative, `./`, `sub/..`, absolute, a symlink, and on a case- or
    /// normalization-insensitive file system another case or NFD.
    #[tokio::test]
    async fn t33_every_spelling_of_a_bound_file_asks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("caf\u{e9}.sh"), "true").unwrap();
        std::fs::create_dir(root.join("sub")).unwrap();
        std::os::unix::fs::symlink(root.join("caf\u{e9}.sh"), root.join("link.sh")).unwrap();
        let (state, _rx) = state(&root);
        let candidate = hook(&root, "sh caf\u{e9}.sh", "x.jsonc");
        state.check(&candidate).await;
        assert!(approve(&state, &candidate, TrustDecision::Session).await);
        let mut spellings = vec![
            "caf\u{e9}.sh".to_owned(),
            "./caf\u{e9}.sh".to_owned(),
            "sub/../caf\u{e9}.sh".to_owned(),
            root.join("caf\u{e9}.sh").to_string_lossy().into_owned(),
            "link.sh".to_owned(),
        ];
        for other in ["CAF\u{c9}.SH", "cafe\u{301}.sh"] {
            if root.join(other).exists() {
                spellings.push(other.to_owned());
            }
        }
        for spelling in spellings {
            let found = real_paths(std::slice::from_ref(&spelling), &root)
                .iter()
                .any(|p| !state.bound_items(p).is_empty());
            assert!(found, "{spelling}: no ask");
        }
    }

    /// TR5 with §4.5: a plugin member is decided by its plugin; its files are bound while the
    /// plugin is approved, and an allowed edit of one un-approves the whole plugin.
    #[tokio::test]
    async fn a_plugin_member_follows_its_plugin_and_an_edit_unapproves_the_plugin() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("fmt.sh"), "true").unwrap();
        std::fs::write(root.join("plugin.jsonc"), "{}").unwrap();
        let (state, _rx) = state(&root);
        let member = hook(&root, "sh fmt.sh", "x.jsonc");
        state.register_plugin(
            "ci",
            Some("1".into()),
            root.join("plugin.jsonc"),
            "plugin ci@1".into(),
            vec![member.item.clone()],
        );
        assert_eq!(state.check(&member).await, Status::Pending);
        assert_eq!(state.pending(TrustKind::Plugin), ["ci"]);
        assert!(
            state.pending(TrustKind::Hook).is_empty(),
            "the member is listed on its own"
        );
        let plugin = state.plugin_candidate("ci").unwrap();
        let hash = item_hash(&plugin.item);
        assert!(
            state
                .decide(
                    TrustKind::Plugin,
                    "ci",
                    &hash,
                    TrustDecision::Session,
                    Some(&plugin)
                )
                .await
        );
        assert_eq!(state.check(&member).await, Status::Approved);
        let path = real_paths(&["fmt.sh".into()], &root).remove(0);
        let items = state.bound_items(&path);
        assert_eq!(items, [(TrustKind::Hook, "fmt".to_owned())]);
        state.unapprove(&items, &path);
        assert_eq!(state.check(&member).await, Status::Pending);
        // a changed manifest is a new plugin hash
        std::fs::write(root.join("plugin.jsonc"), "{ }").unwrap();
        assert_ne!(item_hash(&state.plugin_candidate("ci").unwrap().item), hash);
    }

    /// §5 rule 8: a decision for a hash the live definition no longer has is refused; Reject
    /// holds over a remembered approval for the session; Forget makes it pending again.
    #[tokio::test]
    async fn a_stale_hash_is_refused_and_reject_and_forget_hold() {
        let dir = tempfile::tempdir().unwrap();
        let (state, mut rx) = state(dir.path());
        let old = hook(dir.path(), "echo a", "x.jsonc");
        let new = hook(dir.path(), "echo b", "x.jsonc");
        state.check(&old).await;
        let stale = item_hash(&old.item);
        let refused = state
            .decide(
                TrustKind::Hook,
                "fmt",
                &stale,
                TrustDecision::Session,
                Some(&new),
            )
            .await;
        assert!(!refused);
        assert_eq!(state.check(&new).await, Status::Pending);
        let errors: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|e| match e {
                AgentEvent::Error { message } => Some(message),
                _ => None,
            })
            .collect();
        assert!(
            errors
                .iter()
                .any(|m| m.contains("changed while you were looking: command")),
            "{errors:?}"
        );
        assert!(approve(&state, &new, TrustDecision::Session).await);
        assert!(!approve(&state, &new, TrustDecision::Reject).await);
        assert_eq!(state.check(&new).await, Status::Rejected);
        assert!(!approve(&state, &new, TrustDecision::Forget).await);
        assert_eq!(state.check(&new).await, Status::Pending);
        assert!(
            !state
                .decide(TrustKind::Hook, "fmt", "x", TrustDecision::Session, None)
                .await,
            "no live item, no decision"
        );
    }
}
