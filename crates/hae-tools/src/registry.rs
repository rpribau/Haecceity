//! Name → tool lookup, schema validation and the definitions list sent to the model.
//!
//! Contract (frozen at 0.1): lookup is by exact name, else a unique case-insensitive match;
//! arguments are coerced then validated against the tool's schema before `execute`, and a
//! failure is a [`ToolError::InvalidArguments`] whose text the model sees. The built-in definitions are pinned by the `builtin_definitions`
//! snapshot (see `crate::tool`).

use std::sync::Arc;

use hae_protocol::ToolDefinition;
use serde_json::Value;

use crate::{Tool, ToolError};

/// Registry construction error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistryError {
    #[error("tool {0} is already registered")]
    Duplicate(String),
    #[error("tool {name} has an invalid schema: {message}")]
    InvalidSchema { name: String, message: String },
}

/// The set of tools available to a session. Core builds one per step from the built-ins
/// plus the current MCP tools, then filters by the agent's permissions.
#[derive(Clone, Default)]
pub struct ToolRegistry {
    tools: Vec<Arc<dyn Tool>>,
    /// Compiled `parameters` schema of `tools[i]`.
    validators: Vec<Arc<jsonschema::Validator>>,
}

impl ToolRegistry {
    /// Registry with every built-in tool from [`crate::builtin::all`].
    pub fn with_builtins() -> Self {
        let mut registry = Self::default();
        for tool in crate::builtin::all() {
            registry
                .register(tool)
                .expect("built-in tools have unique names and valid schemas");
        }
        registry
    }

    /// Add a tool; compiles its schema for validation.
    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), RegistryError> {
        let name = tool.name().to_string();
        if self.tools.iter().any(|t| t.name() == name) {
            return Err(RegistryError::Duplicate(name));
        }
        let validator = jsonschema::validator_for(&tool.definition().parameters).map_err(|e| {
            RegistryError::InvalidSchema {
                name: name.clone(),
                message: e.to_string(),
            }
        })?;
        self.tools.push(tool);
        self.validators.push(Arc::new(validator));
        Ok(())
    }

    /// Keep only the tools whose name `keep` accepts.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        let (tools, validators) = std::mem::take(&mut self.tools)
            .into_iter()
            .zip(std::mem::take(&mut self.validators))
            .filter(|(t, _)| keep(t.name()))
            .unzip();
        self.tools = tools;
        self.validators = validators;
    }

    /// Exact name, else a unique case-insensitive match (Nemotron sometimes changes case).
    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.index(name).map(|i| self.tools[i].clone())
    }

    fn index(&self, name: &str) -> Option<usize> {
        if let Some(i) = self.tools.iter().position(|t| t.name() == name) {
            return Some(i);
        }
        let mut matches = self
            .tools
            .iter()
            .enumerate()
            .filter(|(_, t)| t.name().eq_ignore_ascii_case(name));
        match (matches.next(), matches.next()) {
            (Some((i, _)), None) => Some(i),
            _ => None,
        }
    }

    /// Parse `raw_arguments` and validate against the tool's schema. Errors are
    /// [`ToolError::InvalidArguments`] with a message the model can act on.
    pub fn parse_arguments(
        &self,
        name: &str,
        raw_arguments: &str,
    ) -> Result<serde_json::Value, ToolError> {
        let Some(i) = self.index(name) else {
            let mut names: Vec<&str> = self.tools.iter().map(|t| t.name()).collect();
            names.sort_unstable();
            return Err(ToolError::InvalidArguments(format!(
                "unknown tool `{name}`. Available tools: {}",
                names.join(", ")
            )));
        };
        // Tools without parameters are often called with an empty string.
        let raw = if raw_arguments.trim().is_empty() {
            "{}"
        } else {
            raw_arguments
        };
        let mut value: serde_json::Value = serde_json::from_str(raw).map_err(|e| {
            ToolError::InvalidArguments(format!(
                "arguments for `{}` are not valid JSON ({e}). Send a single JSON object.",
                self.tools[i].name()
            ))
        })?;
        coerce(
            self.tools[i].name(),
            &self.tools[i].definition().parameters,
            &mut value,
        );
        let mut missing = false;
        let problems: Vec<String> = self.validators[i]
            .iter_errors(&value)
            .inspect(|e| {
                missing |= matches!(
                    e.kind(),
                    jsonschema::error::ValidationErrorKind::Required { .. }
                ) && e.instance_path().to_string().is_empty();
            })
            .map(|e| plain_problem(&e))
            .collect();
        if problems.is_empty() {
            return Ok(value);
        }
        let (name, schema) = (self.tools[i].name(), self.tools[i].definition().parameters);
        // tuning2: `glob {}` was repeated after a schema dump; the call to make works better.
        match example_call(&schema).filter(|_| missing) {
            Some(example) => Err(ToolError::InvalidArguments(format!(
                "arguments for `{name}` do not match its schema: {}. Call `{name}` with the \
                 required fields, for example: {example}",
                problems.join("; ")
            ))),
            None => Err(ToolError::InvalidArguments(format!(
                "arguments for `{name}` do not match its schema: {}. Expected schema: {schema}",
                problems.join("; ")
            ))),
        }
    }

    /// Definitions of tools for which `visible(name)` is true, sorted by name.
    pub fn definitions(&self, visible: &dyn Fn(&str) -> bool) -> Vec<ToolDefinition> {
        let mut defs: Vec<ToolDefinition> = self
            .tools
            .iter()
            .filter(|t| visible(t.name()))
            .map(|t| t.definition())
            .collect();
        defs.sort_by(|a, b| a.name.cmp(&b.name));
        defs
    }
}

/// `{field: example}` for every required field, from the schema's `examples`; `None` when a
/// required field has none.
fn example_call(schema: &Value) -> Option<Value> {
    let required = schema.get("required")?.as_array()?;
    let mut call = serde_json::Map::new();
    for field in required {
        let field = field.as_str()?;
        let example = schema["properties"][field]["examples"].get(0)?;
        call.insert(field.to_owned(), example.clone());
    }
    Some(call.into())
}

/// A schema error in plain words that name the field, e.g. "`pattern` is required".
fn plain_problem(e: &jsonschema::ValidationError) -> String {
    use jsonschema::error::ValidationErrorKind as Kind;
    let path = e.instance_path().to_string();
    let field = path.trim_start_matches('/');
    match e.kind() {
        Kind::Required { property } => {
            let name = property
                .as_str()
                .map_or(property.to_string(), str::to_string);
            if field.is_empty() {
                format!("`{name}` is required")
            } else {
                format!("`{field}/{name}` is required")
            }
        }
        Kind::AdditionalProperties { unexpected } => format!(
            "unknown field {}",
            unexpected
                .iter()
                .map(|u| format!("`{u}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Kind::Type { .. } if !field.is_empty() => format!("`{field}` has the wrong type: {e}"),
        _ if field.is_empty() => e.to_string(),
        _ => format!("`{field}`: {e}"),
    }
}

/// Nemotron sometimes sends scalars as strings (`"120000"`) and glob/grep patterns wrapped in an
/// extra pair of quotes. Only top-level string values of fields the schema declares are touched;
/// a string that does not parse as the declared type is left for validation to reject. The objects
/// of a top-level array field (`edit`'s `edits`) get the same treatment, one level deep.
fn coerce(tool: &str, schema: &Value, value: &mut Value) {
    let (Some(props), Some(args)) = (
        schema.get("properties").and_then(Value::as_object),
        value.as_object_mut(),
    ) else {
        return;
    };
    for (key, arg) in args.iter_mut() {
        if let (Some(items), Some(array)) = (
            props.get(key).and_then(|f| f.get("items")),
            arg.as_array_mut(),
        ) {
            for item in array.iter_mut().filter(|i| i.is_object()) {
                coerce_fields(tool, items, item);
            }
        }
    }
    coerce_fields(tool, schema, value);
}

fn coerce_fields(tool: &str, schema: &Value, value: &mut Value) {
    let (Some(props), Some(args)) = (
        schema.get("properties").and_then(Value::as_object),
        value.as_object_mut(),
    ) else {
        return;
    };
    for (key, arg) in args.iter_mut() {
        let (Some(field), Some(s)) = (props.get(key), arg.as_str()) else {
            continue;
        };
        if key == "pattern" && matches!(tool, "glob" | "grep") {
            if let Some(inner) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                *arg = inner.into();
            }
            continue;
        }
        let types: Vec<&str> = match &field["type"] {
            Value::String(t) => vec![t.as_str()],
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => continue,
        };
        if types.contains(&"string") {
            continue;
        }
        let s = s.trim();
        let integer = types
            .contains(&"integer")
            .then(|| s.parse::<i64>().ok().map(Value::from));
        let number = types.contains(&"number").then(|| {
            s.parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
        });
        let boolean = types
            .contains(&"boolean")
            .then(|| s.parse::<bool>().ok().map(Value::Bool));
        let coerced = [integer, number, boolean]
            .into_iter()
            .flatten()
            .flatten()
            .next();
        if let Some(v) = coerced {
            *arg = v;
        }
    }
}
