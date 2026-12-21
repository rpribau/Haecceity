use futures::future::BoxFuture;
use hae_protocol::{Todo, TodoStatus, ToolDefinition, keys};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::{Tool, ToolContext, ToolError, ToolOutput};

/// `todowrite`: replace the session todo list (`ToolContext::todos`); output is the list as
/// pretty JSON, title `<n> todos` (non-completed count). Permission `todowrite`.
pub struct TodoWriteTool;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TodoWriteArgs {
    /// The updated todo list
    pub todos: Vec<Todo>,
}

/// Text derived from OpenCode (MIT licence): see NOTICE.md.
const DESCRIPTION: &str = "
Use this tool to create and manage a structured task list for your current coding session. This helps you track progress, organize complex tasks, and demonstrate thoroughness to the user.

When to use this tool:
- Complex multi-step tasks that require 3 or more distinct steps
- When the user provides multiple tasks or asks for a todo list
- After receiving new instructions, to capture the requirements as todos
- When you start a task, mark it in_progress (only one task in_progress at a time)
- After completing a task, mark it completed and add any follow-up tasks you discovered

When NOT to use it: a single, trivial task, or a purely conversational request.

Task states: pending (not started), in_progress (currently working on it), completed (finished and verified), cancelled (no longer needed).
- Update the list in real time; mark tasks completed immediately after finishing them, and only once they are fully done and verified.
- Exactly one task should be in_progress while you are working.
- Each call replaces the whole list.

When in doubt, use this tool.
";

impl Tool for TodoWriteTool {
    fn name(&self) -> &str {
        "todowrite"
    }

    fn definition(&self) -> ToolDefinition {
        super::definition::<TodoWriteArgs>("todowrite", DESCRIPTION)
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let args: TodoWriteArgs = super::parse(args)?;
            super::ask(
                &ctx,
                keys::TODOWRITE,
                vec!["*".into()],
                vec!["*".into()],
                json!({}),
            )
            .await?;
            let open = args
                .todos
                .iter()
                .filter(|t| t.status != TodoStatus::Completed)
                .count();
            let output = serde_json::to_string_pretty(&args.todos)
                .map_err(|e| ToolError::Failed(e.to_string()))?;
            *ctx.todos.lock().unwrap_or_else(|e| e.into_inner()) = args.todos.clone();
            Ok(ToolOutput {
                title: format!("{open} todos"),
                output,
                metadata: json!({ "todos": args.todos }),
            })
        })
    }
}
