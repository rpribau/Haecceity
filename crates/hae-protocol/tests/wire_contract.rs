//! UI2: the wire contract (`docs/design/WIRE-V1.md` §10). The JSON Schema
//! (`schema/wire-v1.schema.json`), the TypeScript (`ui/src/gen/`) and the `visible()` vectors
//! (`tests/visible_vectors.json`) are generated here and compared with the committed files;
//! `HAE_UPDATE_SCHEMA=1 cargo test -p hae-protocol --test wire_contract` rewrites them.
//! Every line of every golden transcript (`tests/wire/*.jsonl`) deserializes into its envelope
//! and into the typed params or result of its method, serializes back to the same JSON value, and
//! validates against the generated schema.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use hae_protocol::catalog::{AgentInfo, CommandInfo, CommandSource, ModelChoice};
use hae_protocol::commands::{Busy, Group, ReplyFormat, Run};
use hae_protocol::wire::*;
use hae_protocol::*;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use ts_rs::{Config, TS, TypeVisitor};

const UPDATE: &str = "HAE_UPDATE_SCHEMA";

/// Calls `$m!` with every type of the contract: the wire's own and every protocol type a client
/// may see (most are also reached through these).
macro_rules! contract_types {
    ($m:ident) => {
        $m!(
            Request,
            Response,
            Notification,
            RpcError,
            TrustRefusal,
            CatalogRefusal,
            CatalogSearchParams,
            CatalogSearchResult,
            CatalogGetParams,
            CatalogGetResult,
            CatalogAddParams,
            CatalogAddResult,
            CatalogRemoveParams,
            CatalogRemoveResult,
            CatalogEntry,
            CatalogRecipe,
            CatalogRemote,
            CatalogInput,
            CatalogAdded,
            SetupStatusResult,
            SetupLocalResult,
            SetupModelsParams,
            SetupModelsResult,
            SetupProvider,
            SetupKeyState,
            Reading,
            ReadingPhase,
            SetupCheck,
            SetupCheckLevel,
            LocalServer,
            SetupErrorKind,
            SetupKeySetParams,
            SetupKeySetResult,
            SetupKeyRemoveParams,
            SetupKeyRemoveResult,
            SetupRefusal,
            SetupKeySource,
            SetupCli,
            SettingsGetParams,
            SettingsGetResult,
            SettingsFile,
            SettingsFileState,
            SettingRow,
            SettingClass,
            Applies,
            SettingOrigin,
            ProjectMay,
            SettingZero,
            SettingKind,
            SettingUnit,
            SettingMap,
            SettingField,
            SettingIdKind,
            SettingsLogEntry,
            SettingsLogChange,
            SettingsSurface,
            SettingsSetParams,
            SettingChange,
            SettingsSetResult,
            SettingsSaved,
            SettingsConfirmation,
            SettingsConfirmLine,
            SettingsConfirmParams,
            SettingsUndoParams,
            SettingsSeenParams,
            SettingsFileParams,
            SettingsFileFix,
            SettingsChangedParams,
            SettingsRefusal,
            SecretSetParams,
            SecretRemoveParams,
            SecretSetResult,
            SignInWhat,
            SignInStartParams,
            SignInStartResult,
            SignInStatusParams,
            SignInStatusResult,
            SignInState,
            SkillInstallParams,
            SkillInstallResult,
            SkillInstallPlan,
            AttachLimits,
            AttachPutParams,
            AttachPutResult,
            AttachDropParams,
            BlobGetParams,
            BlobGetResult,
            TerminalInfo,
            TerminalScope,
            TerminalRow,
            TerminalExit,
            TerminalEnd,
            TerminalRefusal,
            TerminalFolder,
            TerminalListResult,
            TerminalOpenParams,
            TerminalResult,
            TerminalAttachParams,
            TerminalAttachResult,
            TerminalWriteParams,
            TerminalResizeParams,
            TerminalAckParams,
            TerminalRenameParams,
            TerminalIdParams,
            TerminalOutputParams,
            TerminalExitParams,
            SessionRenameParams,
            SessionQueueEditParams,
            SessionQueueChangedParams,
            TeamExportParams,
            TeamExportResult,
            UpdateInfo,
            UpdateStartResult,
            UpdateEndedParams,
            UpdateRefusal,
            FoldersInfo,
            PlacesListResult,
            PlaceProject,
            PlaceKnown,
            PlaceChat,
            PlaceFolder,
            PlacesEditParams,
            PlaceEdit,
            PlacesOpenParams,
            PlacesOpenResult,
            PlacesFoundParams,
            FoldersListParams,
            FoldersListResult,
            FolderRow,
            FoldersWhy,
            SessionMoveParams,
            Moved,
            PlacesRefusal,
            McpOffer,
            QueueChange,
            McpPrompt,
            McpPromptArg,
            Empty,
            PeerInfo,
            Capabilities,
            InitializeParams,
            InitializeResult,
            Transport,
            ProjectInfo,
            Limits,
            SessionListParams,
            SessionListResult,
            SessionOpenParams,
            SessionOpenResult,
            SessionAttachParams,
            AttachResult,
            SlotParams,
            SessionOpParams,
            Accepted,
            CommandsListResult,
            ModelsListResult,
            AgentsListResult,
            TrustListResult,
            Settings,
            UsageSnapshot,
            SeqEvent,
            Snapshot,
            SessionEventParams,
            SessionPromptParams,
            PromptEcho,
            ResyncParams,
            ResyncReason,
            ClosedParams,
            CloseReason,
            AgentEvent,
            Op,
            AttachRef,
            Message,
            AttachKind,
            Attached,
            Picture,
            WentBack,
            RewindWhat,
            Draft,
            FileLeft,
            LeftWhy,
            RewindList,
            RewindTurn,
            RedoInfo,
            RewindPlan,
            FileBack,
            BackHow,
            SeenChanged,
            OutsideCalls,
            RecordState,
            ToolCall,
            ToolDefinition,
            Usage,
            FinishReason,
            Todo,
            TodoStatus,
            TodoPriority,
            PermissionMode,
            PermissionAction,
            PermissionRule,
            Ruleset,
            PermissionRequest,
            PermissionReply,
            ReminderKind,
            TurnEnd,
            McpStatus,
            McpFailure,
            TrustKind,
            TrustItem,
            TrustDefinition,
            McpTrust,
            McpLimits,
            TrustDecision,
            TrustStatus,
            TrustEntry,
            Verdict,
            Evidence,
            Flag,
            Gap,
            CallRef,
            CheckRef,
            CallClass,
            ExitStatus,
            ModelChoice,
            CommandInfo,
            CommandSource,
            AgentInfo,
            hae_protocol::catalog::SessionSummary,
            hae_protocol::catalog::ChatState,
            Group,
            Run,
            Busy,
            ReplyFormat
        )
    };
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn update() -> bool {
    std::env::var_os(UPDATE).is_some()
}

/// Compares `actual` with the committed `path`, or writes it under [`UPDATE`].
fn golden(path: &Path, actual: &str) {
    if update() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, actual).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        committed == actual,
        "{} is stale: run `{UPDATE}=1 cargo test -p hae-protocol --test wire_contract`",
        path.display()
    );
}

/// The JSON Schema of the wire (draft 2020-12): one `$defs` entry per type, the three messages
/// at the root, and the method maps as `x-` keys.
fn schema() -> Value {
    let mut generator = SchemaSettings::draft2020_12().into_generator();
    macro_rules! add {
        ($($t:ty),* $(,)?) => { $( generator.subschema_for::<$t>(); )* };
    }
    contract_types!(add);
    let defs: BTreeMap<String, Value> = generator.take_definitions(true).into_iter().collect();
    let methods: serde_json::Map<String, Value> = (METHODS.iter())
        .map(|(m, p, r)| {
            let p = format!("#/$defs/{p}");
            let r = format!("#/$defs/{r}");
            ((*m).to_owned(), json!({ "params": p, "result": r }))
        })
        .collect();
    let notifications: serde_json::Map<String, Value> = (NOTIFICATIONS.iter())
        .map(|(m, p)| ((*m).to_owned(), json!({ "params": format!("#/$defs/{p}") })))
        .collect();
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Haecceity wire 1",
        "description": "Generated by crates/hae-protocol/tests/wire_contract.rs from the Rust types; do not edit.",
        "x-wire": WIRE_VERSION,
        "x-protocol": PROTOCOL_VERSION,
        "x-methods": methods,
        "x-notifications": notifications,
        "oneOf": [
            { "$ref": "#/$defs/Request" },
            { "$ref": "#/$defs/Response" },
            { "$ref": "#/$defs/Notification" }
        ],
        "$defs": defs,
    })
}

fn schema_text() -> String {
    serde_json::to_string_pretty(&schema()).unwrap() + "\n"
}

#[test]
fn schema_is_current() {
    golden(&root().join("schema/wire-v1.schema.json"), &schema_text());
}

/// Collects the TypeScript file of every type reached, by its output path.
struct Collect {
    cfg: Config,
    files: BTreeMap<PathBuf, String>,
}

impl TypeVisitor for Collect {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        let Some(path) = T::output_path() else {
            return;
        };
        if self.files.contains_key(&path) {
            return;
        }
        let text = T::export_to_string(&self.cfg).expect("exportable");
        self.files.insert(path, text);
        T::visit_dependencies(self);
    }
}

const NOTE: &str = "// Generated by crates/hae-protocol/tests/wire_contract.rs; do not edit.\n";

fn typescript() -> BTreeMap<PathBuf, String> {
    // u64 as `number` (WIRE §10): seq and token counts stay far below 2^53.
    let mut collect = Collect {
        cfg: Config::new().with_large_int("number"),
        files: BTreeMap::new(),
    };
    macro_rules! visit {
        ($($t:ty),* $(,)?) => { $( collect.visit::<$t>(); )* };
    }
    contract_types!(visit);
    let mut files = collect.files;
    let mut index = String::from(NOTE);
    for path in files.keys() {
        let module = path.with_extension("");
        index.push_str(&format!("export type * from \"./{}\";\n", module.display()));
    }
    index.push_str("export type * from \"./methods\";\n");
    let mut methods = String::from(NOTE);
    let mut names: Vec<&str> = (METHODS.iter())
        .flat_map(|(_, p, r)| [*p, *r])
        .chain(NOTIFICATIONS.iter().map(|(_, p)| *p))
        .collect();
    names.sort_unstable();
    names.dedup();
    for name in &names {
        methods.push_str(&format!("import type {{ {name} }} from \"./{name}\";\n"));
    }
    methods.push_str(&format!(
        "\nexport const WIRE_VERSION = {WIRE_VERSION};\nexport const PROTOCOL_VERSION = {PROTOCOL_VERSION};\n\n/** Client requests: method → params and result. */\nexport type Methods = {{\n"
    ));
    for (m, p, r) in METHODS {
        methods.push_str(&format!("  \"{m}\": {{ params: {p}; result: {r} }};\n"));
    }
    methods.push_str(
        "};\n\n/** Server notifications: method → params. */\nexport type Notifications = {\n",
    );
    for (m, p) in NOTIFICATIONS {
        methods.push_str(&format!("  \"{m}\": {p};\n"));
    }
    methods.push_str("};\n");
    files.insert("index.ts".into(), index);
    files.insert("methods.ts".into(), methods);
    files
}

fn ts_files(dir: &Path, base: &Path, out: &mut BTreeMap<PathBuf, String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            ts_files(&path, base, out);
        } else if path.extension().is_some_and(|e| e == "ts") {
            let text = std::fs::read_to_string(&path).unwrap();
            out.insert(path.strip_prefix(base).unwrap().to_path_buf(), text);
        }
    }
}

#[test]
fn typescript_is_current() {
    let dir = root().join("../../ui/src/gen");
    let generated = typescript();
    let mut committed = BTreeMap::new();
    ts_files(&dir, &dir, &mut committed);
    if update() {
        for stale in committed.keys().filter(|p| !generated.contains_key(*p)) {
            std::fs::remove_file(dir.join(stale)).unwrap();
        }
        for (path, text) in &generated {
            golden(&dir.join(path), text);
        }
        return;
    }
    let names = |m: &BTreeMap<PathBuf, String>| m.keys().cloned().collect::<Vec<_>>();
    assert_eq!(
        names(&committed),
        names(&generated),
        "ui/src/gen has other files than the generator writes: run `{UPDATE}=1 cargo test -p hae-protocol --test wire_contract`"
    );
    for (path, text) in &generated {
        golden(&dir.join(path), text);
    }
}

/// Inputs of the `visible()` vectors the TypeScript port is tested on (UI.md §5 rule 3).
const VISIBLE_INPUTS: &[&str] = &[
    "",
    "plain text",
    "two\nlines",
    "tab\there",
    "carriage\r\nreturn",
    "\u{1b}[31mred\u{1b}[0m",
    "bell\u{7}",
    "nul\u{0}byte",
    "del\u{7f}",
    "c1 \u{9b}31m",
    "right-to-left \u{202e}gnp.exe",
    "isolate \u{2066}x\u{2069}",
    "zero\u{200b}width",
    "joiner a\u{200d}b",
    "bom\u{feff}",
    "soft\u{ad}hyphen",
    "nbsp\u{a0}here",
    "ideographic\u{3000}space",
    "four    spaces",
    "three   spaces",
    "\n\n\n\n\nfive newlines",
    "emoji 👍🏽 family 👨‍👩‍👧",
    "accent é and combining e\u{301}",
    "日本語のテキスト",
    "unassigned \u{378}",
    "private use \u{e000}",
    "tag \u{e0041}",
    "variation \u{fe0f}",
    "<script>alert(1)</script>",
    "`code` and *stars* and [link](http://x)",
    "line\u{2028}separator\u{2029}paragraph",
    "\\n is not a newline",
];

fn visible_vectors() -> String {
    let vectors: Vec<Value> = (VISIBLE_INPUTS.iter())
        .map(|i| json!({ "input": i, "output": visible(i) }))
        .collect();
    serde_json::to_string_pretty(&vectors).unwrap() + "\n"
}

#[test]
fn visible_vectors_are_current() {
    golden(
        &root().join("tests/visible_vectors.json"),
        &visible_vectors(),
    );
}

/// `value` read as `T` and written back is `value` again.
fn round<T: Serialize + DeserializeOwned>(value: &Value, what: &str) {
    let typed: T =
        serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{what}: {e}\n{value}"));
    assert_eq!(&serde_json::to_value(&typed).unwrap(), value, "{what}");
}

/// [`round`] for the type named `name` (a name of `METHODS` or `NOTIFICATIONS`).
fn round_named(name: &str, value: &Value, what: &str) {
    macro_rules! by_name {
        ($($t:ident),* $(,)?) => {
            match name {
                $( stringify!($t) => round::<$t>(value, what), )*
                other => panic!("{what}: no type {other} in the contract test"),
            }
        };
    }
    by_name!(
        Empty,
        InitializeParams,
        InitializeResult,
        SessionListParams,
        SessionListResult,
        SessionOpenParams,
        SessionOpenResult,
        SessionAttachParams,
        AttachResult,
        SlotParams,
        SessionOpParams,
        Accepted,
        CommandsListResult,
        ModelsListResult,
        AgentsListResult,
        TrustListResult,
        SessionEventParams,
        SessionPromptParams,
        ResyncParams,
        ClosedParams,
        CatalogSearchParams,
        CatalogSearchResult,
        CatalogGetParams,
        CatalogGetResult,
        CatalogAddParams,
        CatalogAddResult,
        CatalogRemoveParams,
        CatalogRemoveResult,
        SetupStatusResult,
        SetupLocalResult,
        SetupModelsParams,
        SetupModelsResult,
        SetupKeySetParams,
        SetupKeySetResult,
        SetupKeyRemoveParams,
        SetupKeyRemoveResult,
        SettingsGetParams,
        SettingsGetResult,
        SettingsSetParams,
        SettingsSetResult,
        SettingsConfirmParams,
        SettingsUndoParams,
        SettingsSeenParams,
        SettingsFileParams,
        SettingsChangedParams,
        SecretSetParams,
        SecretRemoveParams,
        SecretSetResult,
        SignInStartParams,
        SignInStartResult,
        SignInStatusParams,
        SignInStatusResult,
        SkillInstallParams,
        SkillInstallResult,
        AttachPutParams,
        AttachPutResult,
        AttachDropParams,
        BlobGetParams,
        BlobGetResult,
        TerminalListResult,
        TerminalOpenParams,
        TerminalResult,
        TerminalAttachParams,
        TerminalAttachResult,
        TerminalWriteParams,
        TerminalResizeParams,
        TerminalAckParams,
        TerminalRenameParams,
        TerminalIdParams,
        TerminalOutputParams,
        TerminalExitParams,
        SessionRenameParams,
        SessionQueueEditParams,
        SessionQueueChangedParams,
        TeamExportParams,
        TeamExportResult,
        PlacesListResult,
        PlacesEditParams,
        PlacesOpenParams,
        PlacesOpenResult,
        PlacesFoundParams,
        FoldersListParams,
        FoldersListResult,
        SessionMoveParams
    );
}

/// Validates `value` against `$defs/<name>` of the generated schema.
struct Validators {
    defs: Value,
    cache: HashMap<String, jsonschema::Validator>,
}

impl Validators {
    fn check(&mut self, name: &str, value: &Value, what: &str) {
        let defs = &self.defs;
        let validator = self.cache.entry(name.to_owned()).or_insert_with(|| {
            let schema = json!({
                "$schema": "https://json-schema.org/draft/2020-12/schema",
                "$ref": format!("#/$defs/{name}"),
                "$defs": defs,
            });
            jsonschema::validator_for(&schema).unwrap_or_else(|e| panic!("{name}: {e}"))
        });
        let errors: Vec<String> = validator
            .iter_errors(value)
            .map(|e| e.to_string())
            .collect();
        assert!(
            errors.is_empty(),
            "{what} against {name}: {errors:?}\n{value}"
        );
    }
}

#[test]
fn golden_transcripts_round_trip_and_match_the_schema() {
    let schema = schema();
    let mut validators = Validators {
        defs: schema["$defs"].clone(),
        cache: HashMap::new(),
    };
    let methods: HashMap<&str, (&str, &str)> =
        METHODS.iter().map(|(m, p, r)| (*m, (*p, *r))).collect();
    let notifications: HashMap<&str, &str> = NOTIFICATIONS.iter().copied().collect();
    let mut files: Vec<PathBuf> = std::fs::read_dir(root().join("tests/wire"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    files.sort();
    assert!(files.len() >= 7, "{files:?}");
    let mut lines = 0;
    for file in files {
        // id → method of the last request with that id (several connections reuse ids)
        let mut pending: HashMap<String, String> = HashMap::new();
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        for (n, line) in std::fs::read_to_string(&file).unwrap().lines().enumerate() {
            let what = format!("{name}:{}", n + 1);
            let value: Value = serde_json::from_str(line).unwrap_or_else(|e| panic!("{what}: {e}"));
            lines += 1;
            if value.get("method").is_some() && value.get("id").is_some() {
                round::<Request>(&value, &what);
                validators.check("Request", &value, &what);
                let method = value["method"].as_str().unwrap();
                pending.insert(value["id"].to_string(), method.to_owned());
                if let Some((params, _)) = methods.get(method) {
                    round_named(params, &value["params"], &what);
                    validators.check(params, &value["params"], &what);
                }
            } else if value.get("id").is_some() {
                round::<Response>(&value, &what);
                validators.check("Response", &value, &what);
                let method = pending
                    .get(&value["id"].to_string())
                    .unwrap_or_else(|| panic!("{what}: a response to no request"));
                assert!(
                    value.get("result").is_some() != value.get("error").is_some(),
                    "{what}: exactly one of result and error"
                );
                if let (Some(result), Some((_, ty))) =
                    (value.get("result"), methods.get(method.as_str()))
                {
                    round_named(ty, result, &what);
                    validators.check(ty, result, &what);
                }
            } else {
                round::<Notification>(&value, &what);
                validators.check("Notification", &value, &what);
                let method = value["method"].as_str().unwrap();
                let params = notifications
                    .get(method)
                    .unwrap_or_else(|| panic!("{what}: unknown notification {method}"));
                round_named(params, &value["params"], &what);
                validators.check(params, &value["params"], &what);
            }
        }
    }
    assert!(lines >= 80, "{lines}");
}

#[test]
fn every_method_type_is_in_the_schema_and_the_typescript() {
    let schema = schema();
    let ts = typescript();
    for name in (METHODS.iter())
        .flat_map(|(_, p, r)| [*p, *r])
        .chain(NOTIFICATIONS.iter().map(|(_, p)| *p))
    {
        assert!(schema["$defs"].get(name).is_some(), "{name} not in $defs");
        assert!(
            ts.contains_key(Path::new(&format!("{name}.ts"))),
            "{name}.ts"
        );
    }
    assert_eq!(schema["x-protocol"], json!(PROTOCOL_VERSION));
}

/// The contract types implement both derives: a type added to the protocol without them does
/// not compile here (`contract_types!`), and this names them for the reader.
#[test]
fn contract_types_have_both_derives() {
    fn both<T: JsonSchema + TS>() {}
    macro_rules! check {
        ($($t:ty),* $(,)?) => { $( both::<$t>(); )* };
    }
    contract_types!(check);
}

/// 0.3.1 §2.2 (R11): the key a person types is in the params of `setup/key_set` and nowhere
/// else. Every string property named `key` of the schema is listed here; the others are
/// `CatalogInput.key`, a header's name (§2.1), `KnowledgeRef.key`, a knowledge-store key, and
/// 0.3.2's `SettingMap.key`, `SettingRow.key` and `SettingsLogChange.key`, a setting's name as
/// shown: none is a secret. `SetupProvider.key` is a state.
#[test]
fn only_setup_key_set_params_carries_a_key() {
    let schema = schema();
    let mut string_keys = Vec::new();
    for (name, def) in schema["$defs"].as_object().unwrap() {
        if let Some(key) = def.pointer("/properties/key")
            && key["type"] == "string"
        {
            string_keys.push(name.as_str());
        }
    }
    string_keys.sort_unstable();
    assert_eq!(
        string_keys,
        [
            "CatalogInput",
            "KnowledgeRef",
            "SettingMap",
            "SettingRow",
            "SettingsLogChange",
            "SetupKeySetParams"
        ]
    );
    assert_eq!(
        schema["$defs"]["SetupProvider"]["properties"]["key"]["$ref"],
        "#/$defs/SetupKeyState"
    );
    let params = SetupKeySetParams {
        provider: "nvidia".into(),
        key: "not-a-real-key".into(),
        check: true,
    };
    assert!(!format!("{params:?}").contains("not-a-real-key"));
    for (_, _, result) in METHODS {
        let text = serde_json::to_string(&schema["$defs"][*result]).unwrap();
        assert!(!text.contains("SetupKeySetParams"), "{result}");
    }
}

/// 0.3.2 R5 (SETTINGS-UI.md §6.6): a secret a person types travels in `secrets/set` only, its
/// `Debug` hides it, and no result type can carry it. (`CatalogInput.secret` is a flag.)
#[test]
fn only_secret_set_params_carries_a_secret() {
    let schema = schema();
    let mut holders: Vec<&str> = schema["$defs"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, def)| def.pointer("/properties/secret/type") == Some(&json!("string")))
        .map(|(name, _)| name.as_str())
        .collect();
    holders.sort_unstable();
    assert_eq!(holders, ["SecretSetParams"]);
    let params = SecretSetParams {
        path: vec!["mcp".into(), "docs".into(), "headers".into()],
        name: "Authorization".into(),
        secret: "not-a-real-token".into(),
    };
    assert!(!format!("{params:?}").contains("not-a-real-token"));
    for (_, _, result) in METHODS {
        let text = serde_json::to_string(&schema["$defs"][*result]).unwrap();
        assert!(!text.contains("SecretSetParams"), "{result}");
    }
}

/// 0.3.2 R10 (TERMINAL-PANE.md §8.1): a terminal's bytes are never logged, so no `Debug` shows them.
#[test]
fn no_debug_shows_a_terminals_bytes() {
    let (id, data) = ("t1".to_owned(), "planted-phrase".to_owned());
    let terminal: TerminalRow = serde_json::from_value(json!({"id": "t1", "name": "Terminal 1",
        "shell": "zsh", "cols": 80, "rows": 24, "created_ms": 0}))
    .unwrap();
    for text in [
        format!(
            "{:?}",
            TerminalWriteParams {
                id: id.clone(),
                data: data.clone()
            }
        ),
        format!(
            "{:?}",
            TerminalOutputParams {
                id,
                data: data.clone()
            }
        ),
        format!(
            "{:?}",
            TerminalAttachResult {
                terminal,
                replay: data,
                cut: false
            }
        ),
    ] {
        assert!(!text.contains("planted-phrase"), "{text}");
        assert!(text.contains("_len: 14"), "{text}");
    }
}

/// 0.3.2 `[A1]`: a change names its setting by segments only; a dotted id stays one segment.
#[test]
fn a_setting_is_named_by_its_segments() {
    let schema = schema();
    let change = &schema["$defs"]["SettingChange"]["properties"];
    assert!(
        change.get("key").is_none(),
        "a change carries no dotted key"
    );
    assert_eq!(change["path"]["type"], "array");
    let row = &schema["$defs"]["SettingRow"]["properties"];
    assert_eq!(row["path"]["type"], "array");
    let typed: SettingChange = serde_json::from_value(json!({
        "path": ["forge", "git.example.com", "allow_private"], "value": true, "h": "absent"
    }))
    .unwrap();
    assert_eq!(typed.path[1], "git.example.com");
    // An older page's initialize result (no `settings`) reads as false; false is not written.
    let old = json!({"wire": 1, "protocol": 5, "server": {"name": "hae", "version": "0.3.1"},
        "connection_id": "c1", "transport": "websocket", "paired": true,
        "project": {"root": "/p", "name": "p"}, "yolo_allowed": false,
        "limits": {"max_message_bytes": 1, "max_live_sessions": 1, "ring_bytes": 1}});
    let result: InitializeResult = serde_json::from_value(old.clone()).unwrap();
    assert!(!result.settings);
    assert_eq!(serde_json::to_value(&result).unwrap(), old);
}
