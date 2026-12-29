//! A server's prompts (docs/design/V0.3.2-PART-B.md §5.2): listed after it connects and at each
//! `prompts/list_changed`, and fetched when a person runs one. Every string is the server's, so
//! hostile: names are checked, texts escaped and cut, and its own keys hidden, before any of it
//! leaves this file. A server that never answers `prompts/list` keeps its tools: this runs beside.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use hae_protocol::text::for_model;
use hae_protocol::{McpPrompt, McpPromptArg, McpStatus, visible};
use rmcp::RoleClient;
use rmcp::model::{ContentBlock, GetPromptRequestParams, GetPromptResponse, Role};
use rmcp::service::Peer;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::{Inner, McpManager, clean, hide, secrets_of, timeouts};

/// Prompts offered per server; characters of a name, of a summary; arguments of one prompt.
pub const MAX_PROMPTS: usize = 50;
pub const MAX_NAME: usize = 64;
pub const MAX_SUMMARY: usize = 200;
const MAX_ARGS: usize = 32;
/// Prompts left out that `/mcp` names.
const MAX_LEFT_OUT: usize = 20;

/// What one server offers now.
#[derive(Default)]
pub(crate) struct Listed {
    prompts: Vec<Prompt>,
    /// `(name as shown, why)` of what is not offered.
    left_out: Vec<(String, &'static str)>,
}

/// One prompt of a connected server.
#[derive(Clone)]
pub struct Prompt {
    /// What a person sees of it, safe to show.
    pub offer: McpPrompt,
    /// The arguments' names as the server wrote them, in the order of `offer.args`.
    args: Vec<String>,
    peer: Peer<RoleClient>,
    timeout: Duration,
    /// The keys written in the server's own definition, hidden from whatever it answers.
    secrets: Arc<Vec<String>>,
}

/// One message of a prompt the server returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptPart {
    /// The server wrote it for the `assistant` role.
    pub assistant: bool,
    /// Its text, as the server wrote it but for its keys: the caller escapes and cuts it. A part
    /// that is no text is one line that names it.
    pub text: String,
}

/// `name` can be typed as one part of `/server:prompt`: `[A-Za-z0-9_-]+`, and `.` in a prompt's.
fn plain(name: &str, dot: bool) -> bool {
    !name.is_empty()
        && (name.chars()).all(|c| c.is_ascii_alphanumeric() || "_-".contains(c) || dot && c == '.')
}

impl Listed {
    fn from(
        prompts: Vec<rmcp::model::Prompt>,
        peer: &Peer<RoleClient>,
        timeout: Duration,
        secrets: &Arc<Vec<String>>,
    ) -> Self {
        let mut out = Self::default();
        let mut seen = BTreeSet::new();
        let short = |text: &str, max| for_model(&hide(text, secrets), max);
        for prompt in prompts {
            let args = prompt.arguments.unwrap_or_default();
            let why = if !plain(&prompt.name, true) {
                "not a command name"
            } else if prompt.name.len() > MAX_NAME {
                "its name is over 64 characters"
            } else if args.len() > MAX_ARGS {
                "it has over 32 arguments"
            } else if !seen.insert(prompt.name.clone()) {
                "the server lists that name twice"
            } else if out.prompts.len() == MAX_PROMPTS {
                "over 50 prompts"
            } else {
                out.prompts.push(Prompt {
                    offer: McpPrompt {
                        name: prompt.name,
                        summary: short(
                            prompt.description.as_deref().unwrap_or_default(),
                            MAX_SUMMARY,
                        ),
                        args: (args.iter())
                            .map(|a| McpPromptArg {
                                name: short(&a.name, MAX_NAME),
                                required: a.required == Some(true),
                            })
                            .collect(),
                    },
                    args: args.into_iter().map(|a| a.name).collect(),
                    peer: peer.clone(),
                    timeout,
                    secrets: secrets.clone(),
                });
                continue;
            };
            let name = visible(&short(&prompt.name, MAX_NAME));
            tracing::warn!(prompt = %name, why, "MCP prompt not offered");
            if out.left_out.len() < MAX_LEFT_OUT {
                out.left_out.push((name, why));
            }
        }
        out
    }

    fn same(&self, other: &Self) -> bool {
        self.left_out == other.left_out
            && (self.prompts.iter().map(|p| (&p.offer, &p.args)))
                .eq(other.prompts.iter().map(|p| (&p.offer, &p.args)))
    }
}

impl Prompt {
    /// Ask the server for its text with `values`, one per argument in the listed order (`None`: not
    /// given). `Err`: a sentence safe to show.
    pub async fn get(&self, values: &[Option<String>]) -> Result<Vec<PromptPart>, String> {
        let arguments = (self.args.iter().zip(values))
            .filter_map(|(name, value)| Some((name.clone(), value.clone()?.into())))
            .collect();
        let params = GetPromptRequestParams::new(&self.offer.name).with_arguments(arguments);
        let messages =
            match tokio::time::timeout(self.timeout, self.peer.get_prompt_once(params)).await {
                Err(_) => {
                    return Err(format!(
                        "no answer within {} s (tool_timeout_ms)",
                        self.timeout.as_secs_f64()
                    ));
                }
                Ok(Err(e)) => return Err(clean(&hide(&e.to_string(), &self.secrets))),
                Ok(Ok(GetPromptResponse::Complete(result))) => result.messages,
                Ok(Ok(_)) => return Err("it asked for more input, which is not supported".into()),
            };
        let named = |what: &str| format!("[{what} from the server, not sent]");
        Ok((messages.into_iter())
            .map(|m| PromptPart {
                assistant: m.role == Role::Assistant,
                text: match m.content {
                    ContentBlock::Text(t) => hide(&t.text, &self.secrets),
                    ContentBlock::Image(_) => named("a picture"),
                    ContentBlock::Audio(_) => named("a sound"),
                    ContentBlock::Resource(_) => named("a file"),
                    ContentBlock::ResourceLink(_) => named("a link"),
                    _ => named("something that is no text"),
                },
            })
            .collect())
    }
}

/// Keeps the prompts of `name` as its server lists them, until its connection ends (`changed`
/// closes) or `cancel`. A new list says the server's status again, so whoever follows the statuses
/// looks at what it offers.
pub(crate) async fn follow(
    inner: Arc<Inner>,
    name: String,
    generation: u64,
    peer: Peer<RoleClient>,
    mut changed: mpsc::UnboundedReceiver<()>,
    cancel: CancellationToken,
) {
    let config = &inner.configs[&name];
    let declared = (peer.peer_info()).is_some_and(|info| info.capabilities.prompts.is_some());
    if !declared || !config.options().prompts {
        return;
    }
    if !plain(&name, false) {
        let why = "the server's name cannot be typed in a command";
        let left_out = vec![("its prompts".to_owned(), why)];
        return inner.set_prompts(
            &name,
            generation,
            Listed {
                prompts: Vec::new(),
                left_out,
            },
        );
    }
    let (_, timeout) = timeouts(config);
    let secrets = Arc::new(secrets_of(config));
    loop {
        let listed = tokio::select! {
            _ = cancel.cancelled() => return,
            r = tokio::time::timeout(timeout, peer.list_all_prompts()) => r,
        };
        match listed {
            Ok(Ok(prompts)) => {
                let listed = Listed::from(prompts, &peer, timeout, &secrets);
                inner.set_prompts(&name, generation, listed);
            }
            // The last list stays, as the tools of a server that answers do.
            Ok(Err(e)) => {
                let error = clean(&hide(&e.to_string(), &secrets));
                tracing::warn!(server = %name, %error, "prompts/list failed");
            }
            Err(_) => tracing::warn!(server = %name, "prompts/list timed out"),
        }
        tokio::select! {
            _ = cancel.cancelled() => return,
            more = changed.recv() => if more.is_none() { return },
        }
        // One list answers every change said before it.
        while changed.try_recv().is_ok() {}
    }
}

impl Inner {
    fn set_prompts(&self, name: &str, generation: u64, listed: Listed) {
        let mut servers = self.servers.lock().unwrap();
        let Some(state) = servers.get_mut(name) else {
            return;
        };
        if state.generation != generation
            || state.cancel.is_cancelled()
            || !matches!(state.status, McpStatus::Connected { .. })
            || state.prompts.same(&listed)
        {
            return;
        }
        state.prompts = listed;
        let _ = (self.status_tx).send((name.to_owned(), state.status.clone()));
    }
}

impl McpManager {
    fn listed<T: Default>(&self, server: &str, read: impl FnOnce(&Listed) -> T) -> T {
        let servers = self.inner.servers.lock().unwrap();
        (servers.get(server))
            .filter(|s| matches!(s.status, McpStatus::Connected { .. }))
            .map(|s| read(&s.prompts))
            .unwrap_or_default()
    }

    /// What `server` offers while it is connected, safe to show.
    pub fn prompts(&self, server: &str) -> Vec<McpPrompt> {
        self.listed(server, |l| {
            l.prompts.iter().map(|p| p.offer.clone()).collect()
        })
    }

    /// `(name, why)` of the prompts of `server` that are not offered, safe to show.
    pub fn prompts_left_out(&self, server: &str) -> Vec<(String, &'static str)> {
        self.listed(server, |l| l.left_out.clone())
    }

    /// The prompt `name` of `server` while it is connected.
    pub fn prompt(&self, server: &str, name: &str) -> Option<Prompt> {
        self.listed(server, |l| {
            l.prompts.iter().find(|p| p.offer.name == name).cloned()
        })
    }

    /// Whether a front end has to be told what `server` offers now: something, or nothing after
    /// something. A server that never offered anything is never spoken of.
    pub fn announce(&self, server: &str, something: bool) -> bool {
        let mut announced = self.inner.announced.lock().unwrap();
        if something {
            announced.insert(server.to_owned());
            return true;
        }
        announced.remove(server)
    }

    /// Whether a connected server offers a prompt.
    pub fn offers_prompts(&self) -> bool {
        let servers = self.inner.servers.lock().unwrap();
        (servers.values()).any(|s| {
            matches!(s.status, McpStatus::Connected { .. }) && !s.prompts.prompts.is_empty()
        })
    }
}
