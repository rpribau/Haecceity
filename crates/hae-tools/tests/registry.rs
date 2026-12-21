use std::sync::Arc;

use futures::future::BoxFuture;
use hae_protocol::ToolDefinition;
use hae_tools::{RegistryError, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use serde_json::json;

struct Fake(&'static str);

impl Tool for Fake {
    fn name(&self) -> &str {
        self.0
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: self.0.into(),
            description: "fake".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }
    }

    fn execute(
        &self,
        _args: serde_json::Value,
        _ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async { Ok(ToolOutput::default()) })
    }
}

#[test]
fn registry_get_is_case_insensitive() {
    let mut registry = ToolRegistry::with_builtins();
    assert_eq!(registry.get("read").unwrap().name(), "read");
    assert_eq!(registry.get("Read").unwrap().name(), "read");
    assert_eq!(registry.get("TODOWRITE").unwrap().name(), "todowrite");
    assert!(registry.get("nope").is_none());

    // Two tools differing only in case: exact wins, anything else is ambiguous.
    registry.register(Arc::new(Fake("Foo"))).unwrap();
    registry.register(Arc::new(Fake("foo"))).unwrap();
    assert_eq!(registry.get("Foo").unwrap().name(), "Foo");
    assert!(registry.get("FOO").is_none());
}

#[test]
fn registry_register_duplicate() {
    let mut registry = ToolRegistry::with_builtins();
    assert_eq!(
        registry.register(Arc::new(Fake("bash"))),
        Err(RegistryError::Duplicate("bash".into()))
    );
}

#[test]
fn registry_parse_arguments() {
    let registry = ToolRegistry::with_builtins();
    let ok = registry
        .parse_arguments("read", r#"{"filePath": "/a"}"#)
        .unwrap();
    assert_eq!(ok, json!({"filePath": "/a"}));
    // Case-insensitive lookup also applies here.
    assert!(
        registry
            .parse_arguments("READ", r#"{"filePath": "/a"}"#)
            .is_ok()
    );

    let Err(ToolError::InvalidArguments(msg)) = registry.parse_arguments("read", "{not json")
    else {
        panic!("expected InvalidArguments");
    };
    assert!(msg.contains("not valid JSON"), "{msg}");

    let Err(ToolError::InvalidArguments(msg)) = registry.parse_arguments("read", r#"{}"#) else {
        panic!("expected InvalidArguments");
    };
    assert!(msg.contains("filePath"), "{msg}");

    let Err(ToolError::InvalidArguments(msg)) = registry.parse_arguments(
        "edit",
        r#"{"filePath": "/a", "oldString": 1, "newString": ""}"#,
    ) else {
        panic!("expected InvalidArguments");
    };
    assert!(msg.contains("`oldString` has the wrong type"), "{msg}");

    let Err(ToolError::InvalidArguments(msg)) = registry.parse_arguments("frobnicate", "{}") else {
        panic!("expected InvalidArguments");
    };
    assert!(
        msg.contains("unknown tool") && msg.contains("bash"),
        "{msg}"
    );
}

#[test]
fn registry_definitions_sorted_and_clean() {
    let mut registry = ToolRegistry::with_builtins();
    // The web tools need the process's engine (core registers them); built here so the snapshot pins
    // their definitions with the others'. Nothing is fetched.
    let dir = tempfile::tempdir().unwrap();
    let net = hae_net::Net::new(hae_net::NetConfig {
        allow: Default::default(),
        deny: Default::default(),
        cache_dir: dir.path().join("cache"),
        cache_max_bytes: 0,
        log_file: None,
        global_inflight: 1,
    })
    .unwrap();
    let web = std::sync::Arc::new(
        hae_web::Web::new(std::sync::Arc::new(net), Default::default(), None).unwrap(),
    );
    for tool in [
        std::sync::Arc::new(hae_tools::builtin::WebSearchTool {
            web: web.clone(),
            session: "s".into(),
        }) as std::sync::Arc<dyn hae_tools::Tool>,
        std::sync::Arc::new(hae_tools::builtin::WebFetchTool {
            web,
            session: "s".into(),
        }),
    ] {
        registry.register(tool).unwrap();
    }
    let defs = registry.definitions(&|_| true);
    let names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "bash",
            "edit",
            "glob",
            "grep",
            "list",
            "read",
            "todowrite",
            "web_search",
            "webfetch",
            "write"
        ]
    );
    for def in &defs {
        let text = def.parameters.to_string();
        for banned in ["$schema", "\"title\"", "$ref", "$defs"] {
            assert!(
                !text.contains(banned),
                "{} contains {banned}: {text}",
                def.name
            );
        }
        assert_eq!(def.parameters["type"], "object");
    }
    let visible = registry.definitions(&|name| name != "bash");
    assert_eq!(visible.len(), 9);
    insta::assert_json_snapshot!("builtin_definitions", defs
        .iter()
        .map(|d| json!({"name": d.name, "description": d.description, "parameters": d.parameters}))
        .collect::<Vec<_>>());
}

#[test]
fn registry_coerces_scalar_strings_and_quoted_patterns() {
    let registry = ToolRegistry::with_builtins();
    let args = registry
        .parse_arguments(
            "bash",
            r#"{"command": "ls", "description": "list", "timeout": "120000"}"#,
        )
        .unwrap();
    assert_eq!(args["timeout"], 120000);
    let args = registry
        .parse_arguments(
            "edit",
            r#"{"filePath": "/a", "oldString": "a", "newString": "b", "replaceAll": "true"}"#,
        )
        .unwrap();
    assert_eq!(args["replaceAll"], true);
    // Inside `edits` too, one level of array-of-objects.
    let args = registry
        .parse_arguments(
            "edit",
            r#"{"filePath": "/a", "edits": [{"oldString": "a", "newString": "b", "replaceAll": "true"}]}"#,
        )
        .unwrap();
    assert_eq!(args["edits"][0]["replaceAll"], true);
    for tool in ["glob", "grep"] {
        let args = registry
            .parse_arguments(tool, r#"{"pattern": "\"**/*.hpp\""}"#)
            .unwrap();
        assert_eq!(args["pattern"], "**/*.hpp");
    }
    // Strings for string fields are left alone, quotes included.
    let args = registry
        .parse_arguments("read", r#"{"filePath": "\"/a\""}"#)
        .unwrap();
    assert_eq!(args["filePath"], "\"/a\"");

    let Err(ToolError::InvalidArguments(msg)) = registry.parse_arguments(
        "bash",
        r#"{"command": "ls", "description": "list", "timeout": "soon"}"#,
    ) else {
        panic!("expected InvalidArguments");
    };
    assert!(
        msg.contains("do not match its schema") && msg.contains("`timeout` has the wrong type"),
        "{msg}"
    );
}

/// An MCP-style tool: any registered schema gets the same plain errors.
struct Schema(serde_json::Value);

impl Tool for Schema {
    fn name(&self) -> &str {
        "srv_lookup"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "srv_lookup".into(),
            description: "fake mcp".into(),
            parameters: self.0.clone(),
        }
    }

    fn execute(
        &self,
        _args: serde_json::Value,
        _ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async { Ok(ToolOutput::default()) })
    }
}

#[test]
fn schema_errors_name_the_field() {
    let mut registry = ToolRegistry::with_builtins();
    registry
        .register(Arc::new(Schema(json!({
            "type": "object",
            "properties": {"id": {"type": "integer"}, "tag": {"type": "string"}},
            "required": ["id"],
            "additionalProperties": false
        }))))
        .unwrap();
    let problems = |tool: &str, args: &str| match registry.parse_arguments(tool, args) {
        Err(ToolError::InvalidArguments(msg)) => msg,
        other => panic!("expected InvalidArguments, got {other:?}"),
    };
    // The call to make, with the schema's example, instead of the schema (tuning2: `glob {}`).
    let msg = problems("glob", "{}");
    assert_eq!(
        msg,
        "arguments for `glob` do not match its schema: `pattern` is required. Call `glob` with \
         the required fields, for example: {\"pattern\":\"**/*\"}"
    );
    // No example in the schema: the schema as before.
    let msg = problems("srv_lookup", "{}");
    assert!(
        msg.contains("`id` is required. Expected schema: {"),
        "{msg}"
    );
    let msg = problems("srv_lookup", r#"{"tag": 3}"#);
    assert!(msg.contains("`id` is required"), "{msg}");
    assert!(msg.contains("`tag` has the wrong type"), "{msg}");
    let msg = problems("srv_lookup", r#"{"id": 1, "extra": 2}"#);
    assert!(msg.contains("unknown field `extra`"), "{msg}");
}
