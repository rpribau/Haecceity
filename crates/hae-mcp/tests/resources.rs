//! 0.3.2 MP2 (docs/design/V0.3.2-PART-B.md §5.3): how a server's resources are listed and read,
//! against the stdio fixture. What a person attaches is `hae-core/tests/attach.rs`.
#![cfg(unix)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use hae_config::McpServerConfig;
use hae_mcp::resources::{MAX_RESOURCES, State, TIMEOUT};
use hae_mcp::{McpManager, StatusUpdate};
use hae_protocol::{McpStatus, Picture};
use hae_tools::{OutputLimits, PermissionAsk, PermissionGate, ToolContext, ToolError, ToolOutput};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Keeps what was asked; answers `allow`.
#[derive(Default)]
struct Asks {
    asked: Mutex<Vec<PermissionAsk>>,
    refuse: bool,
}

impl PermissionGate for Asks {
    fn ask(&self, ask: PermissionAsk) -> BoxFuture<'_, Result<(), ToolError>> {
        self.asked.lock().unwrap().push(ask);
        let answer = match self.refuse {
            true => Err(ToolError::Rejected { feedback: None }),
            false => Ok(()),
        };
        Box::pin(async { answer })
    }
}

struct Fx {
    manager: McpManager,
    rx: mpsc::UnboundedReceiver<StatusUpdate>,
    dir: tempfile::TempDir,
}

/// The manager of the fixture as `fx`, with `env` besides and `options` in its entry.
fn start(env: &[(&str, &str)], options: Value) -> Fx {
    let exe = std::env::current_exe().unwrap();
    let path = exe
        .ancestors()
        .nth(2)
        .unwrap()
        .join("examples/fixture_server");
    assert!(path.exists(), "build the fixture first: {}", path.display());
    let dir = tempfile::tempdir().unwrap();
    let mut environment = BTreeMap::from([
        ("HAE_FIXTURE_RESOURCES".to_owned(), "1".to_owned()),
        (
            "HAE_FIXTURE_RESOURCE_LOG".to_owned(),
            dir.path().join("log").display().to_string(),
        ),
    ]);
    environment.extend((env.iter()).map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
    let mut entry = json!({"type": "local", "command": [path], "environment": environment,
        "timeout_ms": 30_000});
    let more = options.as_object().unwrap().clone();
    entry.as_object_mut().unwrap().extend(more);
    let server: McpServerConfig = serde_json::from_value(entry).unwrap();
    let (tx, rx) = mpsc::unbounded_channel();
    let servers = BTreeMap::from([("fx".to_owned(), server)]);
    Fx {
        manager: McpManager::start(servers, vec![PathBuf::from("/tmp")], tx),
        rx,
        dir,
    }
}

impl Fx {
    /// Waits until a status of the server came after which `done` holds.
    async fn until(&mut self, done: impl Fn(&McpManager) -> bool) {
        while !done(&self.manager) {
            let (_, status) = tokio::time::timeout(Duration::from_secs(60), self.rx.recv())
                .await
                .expect("a status")
                .expect("the manager runs");
            assert!(!matches!(status, McpStatus::Failed { .. }), "{status:?}");
        }
    }

    async fn listed(&mut self) {
        self.until(|m| m.resource_count("fx") > 0).await;
    }

    fn log(&self) -> Vec<String> {
        let log = std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default();
        log.lines().map(str::to_owned).collect()
    }

    async fn call(
        &self,
        tool: &str,
        args: Value,
        gate: &Arc<Asks>,
    ) -> Result<ToolOutput, ToolError> {
        let tools = self.manager.tools();
        let tool = tools.iter().find(|t| t.name() == tool).expect("the tool");
        let ctx = ToolContext {
            session_id: "s".into(),
            call_id: "c".into(),
            project_root: PathBuf::from("/tmp"),
            cwd: PathBuf::from("/tmp"),
            no_project: false,
            cancel: CancellationToken::new(),
            permissions: gate.clone(),
            todos: Arc::default(),
            limits: OutputLimits::default(),
            spill_dir: self.dir.path().to_path_buf(),
        };
        tool.execute(args, ctx).await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn resources_are_listed_on_demand_capped_and_escaped() {
    let on = tempfile::tempdir().unwrap();
    let on = on.path().join("on");
    let mut fx = start(
        &[
            ("HAE_FIXTURE_RESOURCES", "many"),
            ("HAE_FIXTURE_RESOURCE_ON", on.to_str().unwrap()),
        ],
        json!({}),
    );
    fx.listed().await;
    // Every page of it, less the address listed twice.
    assert_eq!(fx.manager.resource_count("fx"), 1_208);
    let server = fx.manager.resources("fx").unwrap();
    let all = server.look("");
    assert_eq!(
        (all.state, all.total, all.matches),
        (State::Ready, 1_208, 1_208)
    );
    assert_eq!(all.resources.len(), MAX_RESOURCES);
    // Part of a name finds one past the first 200; so does part of an address, in any case.
    let one = server.look("Item 1199");
    assert_eq!(
        (one.matches, one.resources[0].uri.as_str()),
        (1, "fx://n/1199")
    );
    assert_eq!(
        server.look("FX://NOTE").resources[0].name,
        "ABC-12: Export stops"
    );
    assert_eq!(server.look("invoice").matches, 0);

    let of = |name: &str| {
        (all.resources.iter())
            .find(|r| r.name.starts_with(name))
            .unwrap()
    };
    let hostile = &of("bad");
    assert!(
        hostile.name.starts_with("bad\\u{1b}[2J"),
        "{}",
        hostile.name
    );
    assert!(!hostile.name.contains('\n') && hostile.name.contains("cut by hae"));
    let long = of("a long address");
    assert!(long.uri.contains("cut by hae") && long.uri.chars().count() < 560);
    assert_eq!(
        (of("the screenshot").kind, of("the recording").kind),
        ("image", "other")
    );
    // Looking asked the server nothing; what it lists later comes by itself.
    assert_eq!(fx.log(), ["list"]);
    std::fs::write(&on, "").unwrap();
    fx.until(|m| m.resource_count("fx") == 1_209).await;
    // An address that is shown cut still reaches the server whole.
    let read = server.read(&long.uri, TIMEOUT).await.unwrap();
    assert!(read.text.unwrap().ends_with(&"u".repeat(600)));
    fx.manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_text_resource_is_read_up_to_the_cap() {
    let key = "fixture-EXAMPLE-0not0a0key";
    let mut fx = start(
        &[("HAE_FIXTURE_API_KEY", key)],
        json!({"max_output_chars": 1_000}),
    );
    fx.listed().await;
    let gate = Arc::new(Asks::default());
    let read = |uri: &'static str| fx.call("fx_resources_read", json!({"uri": uri}), &gate);
    assert_eq!(
        read("fx://note").await.unwrap().output,
        "Export stops\nwhen busy"
    );
    let long = read("fx://large").await.unwrap().output;
    assert!(
        long.starts_with("a line of the long one\n") && long.len() < 1_600,
        "{long}"
    );
    // Not listed: the server is asked all the same.
    assert_eq!(
        read("fx://other").await.unwrap().output,
        "the text of fx://other"
    );
    let escaped = read("fx://hostile").await.unwrap().output;
    assert!(escaped.contains("\\u{202e}") && !escaped.contains('\u{202e}'));
    assert_eq!(read("fx://key").await.unwrap().output, "the key is ***.");
    let gone = read("fx://gone").await.unwrap_err().to_string();
    assert!(gone.contains("no such\\u{1b} thing"), "{gone}");
    assert!(matches!(
        fx.call("fx_resources_read", json!({}), &gate).await,
        Err(ToolError::InvalidArguments(_))
    ));
    fx.manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blob_that_is_no_picture_is_refused_by_name() {
    let mut fx = start(&[], json!({}));
    fx.listed().await;
    let gate = Arc::new(Asks::default());
    let out = fx
        .call("fx_resources_read", json!({"uri": "fx://sound"}), &gate)
        .await
        .unwrap();
    assert_eq!(
        out.output,
        "[1 not kept: only text and pictures are read from a server]"
    );
    assert!(out.metadata.get("image").is_none());
    let read = fx
        .manager
        .resources("fx")
        .unwrap()
        .read("fx://sound", TIMEOUT)
        .await
        .unwrap();
    assert_eq!((read.others, read.text, read.refused), (1, None, None));
    assert!(read.picture.is_none());
    fx.manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_resource_is_sniffed_and_capped_as_a_tools_picture() {
    let mut fx = start(&[], json!({}));
    fx.listed().await;
    let gate = Arc::new(Asks::default());
    let out = fx
        .call("fx_resources_read", json!({"uri": "fx://shot"}), &gate)
        .await
        .unwrap();
    assert_eq!(out.output, "[picture: 2x1, image/png, 24 bytes]");
    let image: Picture = serde_json::from_value(out.metadata["image"].clone()).unwrap();
    assert_eq!((image.media_type.as_str(), image.width), ("image/png", 2));
    let out = fx
        .call("fx_resources_read", json!({"uri": "fx://wide"}), &gate)
        .await
        .unwrap();
    assert!(out.metadata.get("image").is_none());
    assert!(
        out.output.starts_with("[a picture was not kept") && out.output.contains("8001x1"),
        "{}",
        out.output
    );
    fx.manager.shutdown().await;
}

/// `[B20]`, and the filters of the entry hold for Haecceity's two as well.
#[tokio::test(flavor = "multi_thread")]
async fn a_servers_own_resources_tool_is_not_replaced() {
    let mut fx = start(&[("HAE_FIXTURE_OWN_READ", "1")], json!({}));
    fx.listed().await;
    let names = fx.manager.tool_names("fx");
    assert_eq!(
        names.iter().filter(|n| *n == "fx_resources_read").count(),
        1
    );
    assert!(names.contains(&"fx_resources_list".to_owned()), "{names:?}");
    assert_eq!(fx.manager.own_resource_tools("fx"), ["resources_read"]);
    let tools = fx.manager.tools();
    let own = tools
        .iter()
        .find(|t| t.name() == "fx_resources_read")
        .unwrap();
    assert_eq!(own.definition().description, "The server's own");
    fx.manager.shutdown().await;

    let mut fx = start(&[], json!({"exclude": ["resources_read"]}));
    fx.listed().await;
    let names = fx.manager.tool_names("fx");
    assert!(names.contains(&"fx_resources_list".to_owned()), "{names:?}");
    assert!(
        !names.contains(&"fx_resources_read".to_owned()),
        "{names:?}"
    );
    assert!(fx.manager.own_resource_tools("fx").is_empty());
    fx.manager.shutdown().await;

    // Off: no tool, no list, and the server is asked nothing.
    let mut fx = start(&[], json!({"resources": false}));
    fx.until(|m| !m.tool_names("fx").is_empty()).await;
    assert_eq!(fx.manager.tool_names("fx").len(), 6);
    assert!(fx.manager.resources("fx").is_none() && fx.log().is_empty());
    fx.manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_two_tools_ask_like_the_servers_tools() {
    let mut fx = start(&[("HAE_FIXTURE_READ_ONLY", "1")], json!({}));
    fx.listed().await;
    let gate = Arc::new(Asks::default());
    let listed = fx
        .call("fx_resources_list", json!({"filter": "note"}), &gate)
        .await
        .unwrap();
    assert_eq!(
        listed.output,
        "fx://note  ABC-12: Export stops (text, 17 bytes)"
    );
    fx.call("fx_resources_read", json!({"uri": "fx://note"}), &gate)
        .await
        .unwrap();
    fx.call("fx_echo", json!({"text": "x"}), &gate)
        .await
        .unwrap();
    {
        let asked = gate.asked.lock().unwrap();
        let of = |i: usize| {
            let a = &asked[i];
            (a.permission.as_str(), a.patterns.clone(), a.always.clone())
        };
        for (i, name) in ["fx_resources_list", "fx_resources_read", "fx_echo"]
            .iter()
            .enumerate()
        {
            assert_eq!(of(i), (*name, vec!["*".to_owned()], vec!["*".to_owned()]));
            assert_eq!(asked[i].metadata["mcp"]["server"], "fx");
        }
        assert_eq!(asked[1].metadata["arguments"], json!({"uri": "fx://note"}));
        // Haecceity vouches for neither: what a server does when it is read is not known.
        assert_eq!(
            fx.manager.tool_hints("fx_resources_read"),
            Some(Default::default())
        );
    }

    let before = fx.log().len();
    let no = Arc::new(Asks {
        refuse: true,
        ..Asks::default()
    });
    for (tool, args) in [
        ("fx_resources_list", json!({})),
        ("fx_resources_read", json!({"uri": "fx://note"})),
    ] {
        assert!(matches!(
            fx.call(tool, args, &no).await,
            Err(ToolError::Rejected { .. })
        ));
    }
    assert_eq!(
        fx.log().len(),
        before,
        "a refused call asks the server nothing"
    );
    fx.manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn haecceity_never_fetches_a_resource_address_itself() {
    let web = hae_fixture_web::FixtureWeb::start().await;
    let uri = format!("https://{}/guide/runtime/", web.addr());
    let mut fx = start(&[("HAE_FIXTURE_RESOURCE_URI", &uri)], json!({}));
    fx.listed().await;
    let gate = Arc::new(Asks::default());
    let file = "file:///etc/hosts".to_owned();
    for uri in [&uri, &file] {
        let out = fx
            .call("fx_resources_read", json!({"uri": uri}), &gate)
            .await
            .unwrap();
        assert_eq!(out.output, format!("the text of {uri}"));
        assert!(fx.log().contains(&format!("read {uri}")));
    }
    assert!(web.requests().is_empty());
    fx.manager.shutdown().await;
}
