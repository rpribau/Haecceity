//! UI6: `hae acp` driven by a scripted ACP client over a stdio-shaped pipe (newline-delimited
//! JSON-RPC), against a scripted provider: initialize, session new and load, a prompt with chunks,
//! tool calls with diffs, the permission round trip, plan and question mapping, cancel, modes and
//! config options, and trust: a pending item is never approved through ACP, a stored approval is
//! honoured.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::{StreamExt, stream};
use hae_host::Host;
use hae_protocol::{FinishReason, ToolCall, Usage};
use hae_provider::{ChatRequest, EventStream, Provider, ProviderError, ProviderEvent};
use serde_json::{Value, json};
use tokio::io::{
    AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf,
};

// ---------- the scripted provider ----------

struct Reply {
    events: Vec<ProviderEvent>,
    stall: bool,
}

#[derive(Default)]
struct Scripted {
    replies: Mutex<VecDeque<Reply>>,
    requests: Mutex<Vec<ChatRequest>>,
}

impl Provider for Scripted {
    fn stream_chat(
        &self,
        request: ChatRequest,
    ) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        self.requests.lock().unwrap().push(request);
        let reply = self.replies.lock().unwrap().pop_front();
        Box::pin(async move {
            match reply {
                Some(Reply { events, stall }) => {
                    let s = stream::iter(events.into_iter().map(Ok));
                    Ok(if stall {
                        s.chain(stream::pending()).boxed()
                    } else {
                        s.boxed()
                    })
                }
                None => Err(ProviderError::BadRequest {
                    message: "script exhausted".into(),
                }),
            }
        })
    }

    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

fn usage() -> Usage {
    Usage {
        prompt_tokens: 50,
        completion_tokens: 50,
        reasoning_tokens: 0,
        total_tokens: 100,
        cached_tokens: 0,
    }
}

fn finish(mut events: Vec<ProviderEvent>, reason: FinishReason) -> Reply {
    events.push(ProviderEvent::Usage(usage()));
    events.push(ProviderEvent::Finish(reason));
    Reply {
        events,
        stall: false,
    }
}

fn text(parts: &[&str]) -> Reply {
    let events = parts
        .iter()
        .map(|p| ProviderEvent::TextDelta((*p).into()))
        .collect();
    finish(events, FinishReason::Stop)
}

fn thought(reasoning: &str, answer: &str) -> Reply {
    finish(
        vec![
            ProviderEvent::ReasoningDelta(reasoning.into()),
            ProviderEvent::TextDelta(answer.into()),
        ],
        FinishReason::Stop,
    )
}

fn call(id: &str, name: &str, args: Value) -> Reply {
    finish(
        vec![ProviderEvent::ToolCall(ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: args.to_string(),
        })],
        FinishReason::ToolCalls,
    )
}

fn stall(text: &str) -> Reply {
    Reply {
        events: vec![ProviderEvent::TextDelta(text.into())],
        stall: true,
    }
}

// ---------- a host on temporary folders ----------

struct Env {
    dir: tempfile::TempDir,
    provider: Arc<Scripted>,
    /// The environment the config reads (`{env:NAME}`).
    vars: std::collections::BTreeMap<String, String>,
}

impl Env {
    fn new(project_config: Option<Value>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir_all(project.join(".git")).unwrap();
        std::fs::create_dir_all(dir.path().join("global")).unwrap();
        std::fs::write(
            dir.path().join("global/hae.jsonc"),
            r#"{"learn": {"ledger": false}}"#,
        )
        .unwrap();
        if let Some(config) = project_config {
            std::fs::write(project.join("hae.jsonc"), config.to_string()).unwrap();
        }
        Self {
            dir,
            provider: Arc::default(),
            vars: Default::default(),
        }
    }

    fn project(&self) -> std::path::PathBuf {
        self.dir.path().join("project").canonicalize().unwrap()
    }

    fn options(&self) -> hae_config::LoadOptions {
        hae_config::LoadOptions {
            cwd: self.project(),
            global_dir: Some(self.dir.path().join("global")),
            env: self.vars.clone(),
            ..hae_config::LoadOptions::default()
        }
    }

    fn loaded(&self) -> hae_config::LoadedConfig {
        hae_config::load(&self.options()).unwrap()
    }

    fn script(&self, replies: Vec<Reply>) {
        self.provider.replies.lock().unwrap().extend(replies);
    }

    /// `hae acp` on a pipe; the client end.
    fn start(&self) -> Acp {
        let host = Host::from_parts(
            self.loaded(),
            self.provider.clone(),
            self.project(),
            Vec::new(),
            self.dir.path().join("data"),
            Some(self.dir.path().join("state")),
        )
        .unwrap()
        // As `hae acp` (main.rs): `/skills reload` loads the config files again.
        .with_reload(self.options());
        let (client, server) = tokio::io::duplex(1 << 20);
        let (read, write) = tokio::io::split(server);
        let task = tokio::spawn(hae_acp::serve(host, read, write));
        let (read, write) = tokio::io::split(client);
        Acp {
            write,
            lines: BufReader::new(read).lines(),
            next: 0,
            notes: Vec::new(),
            asks: Vec::new(),
            policy: Box::new(|_| None),
            task,
        }
    }
}

// ---------- the scripted ACP client ----------

type Policy = Box<dyn FnMut(&Value) -> Option<String> + Send>;

struct Acp {
    write: WriteHalf<DuplexStream>,
    lines: Lines<BufReader<ReadHalf<DuplexStream>>>,
    next: u64,
    /// Every notification received, in order.
    notes: Vec<Value>,
    /// Every `session/request_permission` received.
    asks: Vec<Value>,
    /// Picks the option id for an ask (`None`: the `cancelled` outcome).
    policy: Policy,
    task: tokio::task::JoinHandle<Result<(), agent_client_protocol::Error>>,
}

impl Acp {
    async fn send(&mut self, message: Value) {
        let mut line = message.to_string();
        line.push('\n');
        self.write.write_all(line.as_bytes()).await.unwrap();
    }

    async fn request(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let id = self.next;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        id
    }

    async fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}))
            .await;
    }

    /// One message from the agent; requests from it are answered here by the policy.
    async fn read(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(30), self.lines.next_line())
            .await
            .expect("the agent went quiet")
            .unwrap()
            .expect("the agent closed its output");
        let message: Value = serde_json::from_str(&line).unwrap();
        if std::env::var("ACP_TRACE").is_ok() {
            eprintln!("<< {line}");
        }
        if message.get("method").is_some() && message.get("id").is_some() {
            assert_eq!(message["method"], "session/request_permission", "{message}");
            self.asks.push(message.clone());
            let outcome = match (self.policy)(&message["params"]) {
                Some(option) => json!({"outcome": "selected", "optionId": option}),
                None => json!({"outcome": "cancelled"}),
            };
            let id = message["id"].clone();
            self.send(json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}}))
                .await;
        } else if message.get("method").is_some() {
            self.notes.push(message.clone());
        }
        message
    }

    async fn response(&mut self, id: u64) -> Value {
        loop {
            let message = self.read().await;
            if message.get("method").is_none() && message["id"] == json!(id) {
                return message;
            }
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.request(method, params).await;
        self.response(id).await
    }

    async fn result(&mut self, method: &str, params: Value) -> Value {
        let answer = self.call(method, params).await;
        assert!(answer.get("error").is_none(), "{method}: {answer}");
        answer["result"].clone()
    }

    async fn initialize(&mut self) -> Value {
        self.result(
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": {}, "clientInfo": {"name": "script", "version": "1"}}),
        )
        .await
    }

    async fn new_session(&mut self, cwd: &std::path::Path) -> (String, Value) {
        let result = self
            .result("session/new", json!({"cwd": cwd, "mcpServers": []}))
            .await;
        let id = result["sessionId"].as_str().unwrap().to_owned();
        assert!(
            !self.notes.iter().any(|n| n["params"]["sessionId"] == id),
            "an update came before the session was announced"
        );
        (id, result)
    }

    async fn prompt(&mut self, session: &str, text: &str) -> Value {
        self.call(
            "session/prompt",
            json!({"sessionId": session, "prompt": [{"type": "text", "text": text}]}),
        )
        .await
    }

    /// Reads until a notification matches.
    async fn until(&mut self, what: impl Fn(&Value) -> bool) -> Value {
        if let Some(n) = self.notes.iter().find(|n| what(n)) {
            return n.clone();
        }
        loop {
            let message = self.read().await;
            if message.get("method").is_some() && message.get("id").is_none() && what(&message) {
                return message;
            }
        }
    }

    /// The `session/update`s of one kind, in order.
    fn updates(&self, kind: &str) -> Vec<Value> {
        self.notes
            .iter()
            .filter(|n| {
                n["method"] == "session/update" && n["params"]["update"]["sessionUpdate"] == kind
            })
            .map(|n| n["params"]["update"].clone())
            .collect()
    }

    fn said(&self, kind: &str) -> String {
        self.updates(kind)
            .iter()
            .filter_map(|u| u["content"]["text"].as_str())
            .collect()
    }

    /// Stdin closes: the adapter saves and stops.
    async fn close(mut self) {
        self.write.shutdown().await.unwrap();
        tokio::time::timeout(Duration::from_secs(30), self.task)
            .await
            .expect("the adapter did not stop")
            .unwrap()
            .unwrap();
    }
}

fn update_kind(kind: &'static str) -> impl Fn(&Value) -> bool {
    move |n| n["params"]["update"]["sessionUpdate"] == kind
}

fn option_ids(ask: &Value) -> Vec<String> {
    ask["params"]["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["optionId"].as_str().unwrap().to_owned())
        .collect()
}

// ---------- the tests ----------

#[tokio::test(flavor = "multi_thread")]
async fn initialize_new_prompt_with_chunks_and_load() {
    let env = Env::new(None);
    env.script(vec![
        text(&["Hel", "lo"]),
        thought("thinking it over", "Done."),
    ]);
    let mut acp = env.start();
    let init = acp.initialize().await;
    assert_eq!(init["protocolVersion"], 1);
    assert_eq!(init["agentCapabilities"]["loadSession"], true);
    assert_eq!(init["agentInfo"]["name"], "hae");
    // MCP servers from the editor are not taken: no MCP capability offered.
    assert!(init["agentCapabilities"]["mcpCapabilities"]["http"] != true);

    // A cwd outside the project is refused.
    let outside = acp
        .call("session/new", json!({"cwd": "/", "mcpServers": []}))
        .await;
    assert_eq!(outside["error"]["code"], -32602, "{outside}");
    let relative = acp
        .call("session/new", json!({"cwd": "project", "mcpServers": []}))
        .await;
    assert_eq!(relative["error"]["code"], -32602, "{relative}");

    let (session, result) = acp.new_session(&env.project()).await;
    assert!(session.starts_with("ses"), "{result}");
    assert_eq!(result["modes"]["currentModeId"], "manual");
    let modes: Vec<&str> = result["modes"]["availableModes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(modes, ["manual", "accept-edits", "plan", "auto"], "no yolo");
    let options: Vec<&str> = result["configOptions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap())
        .collect();
    assert_eq!(&options[..2], ["mode", "model"]);
    let commands = acp.until(update_kind("available_commands_update")).await;
    let names: Vec<&str> = commands["params"]["update"]["availableCommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"status") && names.contains(&"plan"),
        "{names:?}"
    );
    for absent in [
        "exit", "quit", "new", "resume", "branch", "rewind", "undo", "redo", "retry",
    ] {
        assert!(!names.contains(&absent), "{absent}: {names:?}");
    }

    // A prompt streams chunks and ends with end_turn.
    let answer = acp.prompt(&session, "say hello").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn", "{answer}");
    let chunks: Vec<String> = acp
        .updates("agent_message_chunk")
        .iter()
        .filter_map(|u| u["content"]["text"].as_str().map(str::to_owned))
        .collect();
    assert!(chunks.windows(2).any(|w| w == ["Hel", "lo"]), "{chunks:?}");

    let answer = acp.prompt(&session, "think").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn");
    assert_eq!(acp.said("agent_thought_chunk"), "thinking it over");
    // The verdict's summary closes the turn; the whole verdict rides in `_meta.hae`.
    let verdicts: Vec<Value> = acp
        .updates("agent_message_chunk")
        .into_iter()
        .filter(|u| u["_meta"]["hae"]["verdict"].is_object())
        .collect();
    assert_eq!(verdicts.len(), 2, "one verdict per turn");

    // A slash command the engine answers ends the prompt at its reply.
    let answer = acp.prompt(&session, "/status").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn", "{answer}");

    // The editor owns session switches.
    let answer = acp.prompt(&session, "/new").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn");
    assert!(
        acp.said("agent_message_chunk")
            .contains("/new is not available here")
    );

    // Errors: an unknown session, an empty prompt, an image.
    let unknown = acp.prompt("ses_nope", "hi").await;
    assert_eq!(unknown["error"]["code"], -32602);
    let empty = acp.prompt(&session, "  ").await;
    assert_eq!(empty["error"]["code"], -32602);
    let image = acp
        .call(
            "session/prompt",
            json!({"sessionId": session, "prompt": [{"type": "image", "data": "AA==", "mimeType": "image/png"}]}),
        )
        .await;
    assert_eq!(image["error"]["code"], -32602);
    acp.close().await;

    // A new adapter loads the saved session: the conversation is replayed before the answer.
    let mut acp = env.start();
    acp.initialize().await;
    let bad = acp
        .call(
            "session/load",
            json!({"sessionId": "../../etc", "cwd": env.project(), "mcpServers": []}),
        )
        .await;
    assert_eq!(bad["error"]["code"], -32602);
    let id = acp
        .request(
            "session/load",
            json!({"sessionId": session, "cwd": env.project(), "mcpServers": []}),
        )
        .await;
    let loaded = acp.response(id).await;
    assert!(loaded.get("error").is_none(), "{loaded}");
    assert_eq!(acp.said("user_message_chunk"), "say hellothink");
    assert!(acp.said("agent_message_chunk").contains("Hello"));
    assert!(acp.said("agent_thought_chunk").contains("thinking it over"));
    env.script(vec![text(&["again"])]);
    let answer = acp.prompt(&session, "once more").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn");
    acp.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tool_calls_diffs_and_the_permission_round_trip() {
    let env = Env::new(None);
    // The knowledge model tier would take a scripted reply after the tool turn (KC4).
    std::fs::write(
        env.dir.path().join("global/hae.jsonc"),
        r#"{"learn": {"ledger": false}, "knowledge": {"model": {"mode": "off"}}}"#,
    )
    .unwrap();
    env.script(vec![
        call(
            "c1",
            "write",
            json!({"filePath": "a.txt", "content": "one\n"}),
        ),
        text(&["written"]),
        call(
            "c2",
            "write",
            json!({"filePath": "b.txt", "content": "two\n"}),
        ),
    ]);
    let mut acp = env.start();
    acp.initialize().await;
    let (session, _) = acp.new_session(&env.project()).await;
    acp.policy = Box::new(|_| Some("allow_once".into()));
    let answer = acp.prompt(&session, "write a.txt").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn", "{answer}");
    assert_eq!(
        std::fs::read_to_string(env.project().join("a.txt")).unwrap(),
        "one\n"
    );
    // The call, then the ask about it, then its result with the diff.
    let started = acp.updates("tool_call");
    assert_eq!(started[0]["toolCallId"], "c1");
    assert_eq!(started[0]["kind"], "edit");
    assert!(matches!(
        started[0]["status"].as_str(),
        None | Some("pending")
    ));
    assert_eq!(acp.asks.len(), 1);
    let ask = &acp.asks[0];
    assert_eq!(ask["params"]["sessionId"], session);
    assert_eq!(ask["params"]["toolCall"]["toolCallId"], "c1");
    let ids = option_ids(ask);
    assert_eq!(ids.first().map(String::as_str), Some("allow_once"));
    assert_eq!(ids.last().map(String::as_str), Some("reject_once"));
    let done = acp.updates("tool_call_update");
    let done = done.iter().find(|u| u["toolCallId"] == "c1").unwrap();
    assert_eq!(done["status"], "completed");
    let shown: String = done["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["content"]["text"].as_str())
        .collect();
    assert!(
        shown.contains("```diff") && shown.contains("+one"),
        "{shown}"
    );

    // A reject without feedback ends the turn: refusal, and nothing is written.
    acp.policy = Box::new(|_| Some("reject_once".into()));
    let answer = acp.prompt(&session, "write b.txt").await;
    assert_eq!(answer["result"]["stopReason"], "refusal", "{answer}");
    assert!(!env.project().join("b.txt").exists());
    let failed = acp.updates("tool_call_update");
    assert!(
        failed
            .iter()
            .any(|u| u["toolCallId"] == "c2" && u["status"] == "failed")
    );

    // An option the ask did not offer is a reject, never an approval.
    env.script(vec![call(
        "c3",
        "write",
        json!({"filePath": "c.txt", "content": "3"}),
    )]);
    acp.policy = Box::new(|_| Some("allow_everything".into()));
    let answer = acp.prompt(&session, "write c.txt").await;
    assert_eq!(answer["result"]["stopReason"], "refusal");
    assert!(!env.project().join("c.txt").exists());
    acp.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_and_question_mapping_modes_and_options() {
    let env = Env::new(None);
    env.script(vec![
        call(
            "q1",
            "ask_user",
            json!({"question": "Which colour?", "options": ["red", "blue"]}),
        ),
        call("p1", "exit_plan", json!({"plan": "1. paint it blue"})),
        text(&["planned"]),
    ]);
    let mut acp = env.start();
    acp.initialize().await;
    let (session, _) = acp.new_session(&env.project()).await;
    // Mode through session/set_mode; the editor hears the change.
    let set = acp
        .result(
            "session/set_mode",
            json!({"sessionId": session, "modeId": "plan"}),
        )
        .await;
    assert!(set.is_object());
    let changed = acp.until(update_kind("current_mode_update")).await;
    assert_eq!(changed["params"]["update"]["currentModeId"], "plan");
    let yolo = acp
        .call(
            "session/set_mode",
            json!({"sessionId": session, "modeId": "yolo"}),
        )
        .await;
    assert_eq!(yolo["error"]["code"], -32602, "{yolo}");

    acp.policy = Box::new(|params| {
        let ids: Vec<&str> = params["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["optionId"].as_str().unwrap())
            .collect();
        if ids.contains(&"answer_1") {
            Some("answer_1".into())
        } else {
            Some("approve_accept_edits".into())
        }
    });
    let answer = acp.prompt(&session, "plan the paint job").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn", "{answer}");
    assert_eq!(acp.asks.len(), 2);
    assert_eq!(
        option_ids(&acp.asks[0]),
        ["answer_0", "answer_1", "answer_in_chat"]
    );
    assert_eq!(
        option_ids(&acp.asks[1]),
        ["approve_accept_edits", "approve_manual", "keep_planning"]
    );
    let plan_text = acp.asks[1]["params"]["toolCall"]["content"][0]["content"]["text"].clone();
    assert_eq!(plan_text, "1. paint it blue");
    // The answer reached the model as the tool result; the plan approval switched the mode.
    let second = serde_json::to_string(&env.provider.requests.lock().unwrap()[1].messages).unwrap();
    assert!(second.contains("blue"), "{second}");
    let modes: Vec<Value> = acp
        .updates("current_mode_update")
        .iter()
        .map(|u| u["currentModeId"].clone())
        .collect();
    assert_eq!(modes.last().unwrap(), "accept-edits", "{modes:?}");

    // Config options: an unknown value is refused, a known one answers the whole list.
    let bad = acp
        .call(
            "session/set_config_option",
            json!({"sessionId": session, "configId": "mode", "value": "yolo"}),
        )
        .await;
    assert_eq!(bad["error"]["code"], -32602, "{bad}");
    let options = acp
        .result(
            "session/set_config_option",
            json!({"sessionId": session, "configId": "mode", "value": "auto"}),
        )
        .await;
    let mode = options["configOptions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == "mode")
        .unwrap()
        .clone();
    assert_eq!(mode["currentValue"], "auto");
    acp.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_ends_the_prompt_cancelled() {
    let env = Env::new(None);
    env.script(vec![stall("working"), text(&["after"])]);
    let mut acp = env.start();
    acp.initialize().await;
    let (session, _) = acp.new_session(&env.project()).await;
    let id = acp
        .request(
            "session/prompt",
            json!({"sessionId": session, "prompt": [{"type": "text", "text": "go"}]}),
        )
        .await;
    acp.until(|n| n["params"]["update"]["content"]["text"] == "working")
        .await;
    acp.notify("session/cancel", json!({"sessionId": session}))
        .await;
    let answer = acp.response(id).await;
    assert_eq!(answer["result"]["stopReason"], "cancelled", "{answer}");
    // The session still works.
    let answer = acp.prompt(&session, "again").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn");
    acp.close().await;
}

/// More sessions than live slots: the oldest saved idle one is closed and resumed on its next
/// prompt.
#[tokio::test(flavor = "multi_thread")]
async fn sessions_beyond_the_limit_are_closed_and_resumed() {
    let env = Env::new(None);
    let mut acp = env.start();
    acp.initialize().await;
    let mut sessions = Vec::new();
    for i in 0..hae_acp::MAX_LIVE {
        let (session, _) = acp.new_session(&env.project()).await;
        env.script(vec![text(&[&format!("answer {i}")])]);
        let answer = acp.prompt(&session, "hi").await;
        assert_eq!(answer["result"]["stopReason"], "end_turn");
        sessions.push(session);
    }
    let (extra, _) = acp.new_session(&env.project()).await;
    env.script(vec![text(&["extra"]), text(&["first again"])]);
    assert_eq!(
        acp.prompt(&extra, "hi").await["result"]["stopReason"],
        "end_turn"
    );
    let answer = acp.prompt(&sessions[0], "are you there").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn", "{answer}");
    assert!(acp.said("agent_message_chunk").contains("first again"));
    acp.close().await;
}

/// The row's test: whatever the editor answers, a pending trust item stays pending.
/// SK5: `/skills reload` from the editor: a project skill written after the session started is
/// offered to the next request; one deleted is gone.
#[tokio::test(flavor = "multi_thread")]
async fn skills_reload_takes_a_new_project_skill() {
    let env = Env::new(None);
    env.script(vec![text(&["hi"]), text(&["hi"])]);
    let mut acp = env.start();
    acp.initialize().await;
    let (session, _) = acp.new_session(&env.project()).await;
    let dir = env.project().join(".hae/skills/fresh");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        "---\nname: fresh\ndescription: Use when fresh.\n---\nBody.\n",
    )
    .unwrap();
    let answer = acp.prompt(&session, "/skills reload").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn", "{answer}");
    let said = acp.said("agent_message_chunk");
    assert!(
        said.contains("skills reloaded: 1") && said.contains("added: fresh"),
        "{said}"
    );
    acp.prompt(&session, "hello").await;
    let offered = |request: &ChatRequest| {
        (request.tools.iter()).any(|t| t.name == "skill" && t.description.contains("fresh"))
    };
    assert!(offered(
        env.provider.requests.lock().unwrap().last().unwrap()
    ));
    std::fs::remove_dir_all(&dir).unwrap();
    acp.prompt(&session, "/skills reload").await;
    assert!(acp.said("agent_message_chunk").contains("removed: fresh"));
    acp.prompt(&session, "hello").await;
    assert!(!offered(
        env.provider.requests.lock().unwrap().last().unwrap()
    ));
    acp.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pending_trust_item_is_never_approved_through_acp() {
    let env = Env::new(Some(json!({
        "permission": "allow",
        "command": {"hello": {"template": "say: !`touch ran`"}},
        "hooks": {"fmt": {"event": "turn_end", "command": "touch hooked"}}
    })));
    env.script(vec![text(&["hi"]), text(&["hi"])]);
    let mut acp = env.start();
    acp.initialize().await;
    // The most permissive editor there is: it picks "always" when offered, else the first.
    acp.policy = Box::new(|params| {
        let ids: Vec<String> = params["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["optionId"].as_str().unwrap().to_owned())
            .collect();
        Some(if ids.contains(&"allow_always".to_owned()) {
            "allow_always".into()
        } else {
            ids[0].clone()
        })
    });
    let (session, _) = acp.new_session(&env.project()).await;
    // The editor is told what waits and where to approve it.
    for item in ["hook `fmt`", "command `hello`"] {
        let notice = acp
            .until(|n| {
                n["params"]["update"]["content"]["text"]
                    .as_str()
                    .is_some_and(|t| t.contains(item) && t.contains("waits for approval"))
            })
            .await;
        let told = notice["params"]["update"]["content"]["text"]
            .as_str()
            .unwrap();
        assert!(told.contains("run `hae` or `hae serve`"), "{told}");
    }
    let answer = acp.prompt(&session, "/hello").await;
    assert!(answer.get("error").is_none(), "{answer}");
    let answer = acp.prompt(&session, "plain turn").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn");
    // Neither the command's snippet nor the hook ran; nothing was remembered.
    assert!(!env.project().join("ran").exists());
    assert!(!env.project().join("hooked").exists());
    for ask in &acp.asks {
        let ids = option_ids(ask);
        let permission = ask["params"]["toolCall"]["title"].as_str().unwrap_or("");
        if permission.contains("Project code") {
            assert_eq!(ids, ["reject_once"]);
        }
    }
    let trust = env.dir.path().join("state/trust");
    let remembered = std::fs::read_dir(&trust)
        .map(|d| {
            d.flatten()
                .flat_map(|e| std::fs::read_dir(e.path()).into_iter().flatten())
                .count()
        })
        .unwrap_or(0);
    assert_eq!(remembered, 0, "no approval stored");
    acp.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_approval_is_honoured() {
    let env = Env::new(Some(json!({
        "hooks": {"fmt": {"event": "turn_end", "command": "touch hooked"}}
    })));
    let loaded = env.loaded();
    let hook = loaded.config.hooks["fmt"].clone();
    let ctx = hae_core::TrustContext::new(&loaded);
    let mut store = hae_core::TrustStore::open(Some(&env.dir.path().join("state")), &env.project());
    store.remember(&ctx.hook("fmt", &hook)).unwrap();
    env.script(vec![text(&["hi"])]);
    let mut acp = env.start();
    acp.initialize().await;
    let (session, _) = acp.new_session(&env.project()).await;
    let answer = acp.prompt(&session, "go").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn");
    assert!(
        !acp.said("agent_message_chunk").contains("approval"),
        "nothing waits"
    );
    // The approved hook ran at the turn's end.
    for _ in 0..50 {
        if env.project().join("hooked").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(env.project().join("hooked").exists());
    acp.close().await;
}

/// Planted secrets never reach the editor (UI4b's test, over ACP): a provider key in the
/// environment, referenced by the config, and a project MCP server's environment value.
#[tokio::test(flavor = "multi_thread")]
async fn planted_secrets_never_reach_the_editor() {
    const KEY: &str = "nvapi-PLANTED-acp-0123456789";
    const VALUE: &str = "mcp-PLANTED-acp-value";
    let env = Env::new(Some(json!({
        "provider": {"headers": {"X-Key": "{env:ACP_TEST_KEY}"}},
        "mcp": {"local": {"type": "local", "command": ["true"], "environment": {"TOKEN": "{env:ACP_TEST_MCP}", "PLAIN": VALUE}}}
    })));
    let mut env = env;
    env.vars.insert("ACP_TEST_KEY".into(), KEY.into());
    env.vars.insert("ACP_TEST_MCP".into(), VALUE.into());
    env.script(vec![text(&["ok"])]);
    let mut acp = env.start();
    acp.policy = Box::new(|_| Some("allow_once".into()));
    let mut seen = Vec::new();
    seen.push(acp.initialize().await);
    let (session, result) = acp.new_session(&env.project()).await;
    seen.push(result);
    for command in ["/config", "/doctor", "/status", "/mcp", "/trust", "/memory"] {
        seen.push(acp.prompt(&session, command).await);
    }
    seen.push(acp.prompt(&session, "a turn").await);
    let all = format!("{seen:?}{:?}{:?}", acp.notes, acp.asks);
    assert!(!all.contains(KEY), "the provider key leaked");
    assert!(!all.contains(VALUE), "the MCP environment value leaked");
    acp.close().await;
}
