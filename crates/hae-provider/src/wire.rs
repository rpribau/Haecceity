//! `ChatRequest` → chat-completions JSON body (nemotron.md §2–§4).

use hae_protocol::Message;
use serde_json::{Map, Value, json};

use crate::{ChatRequest, ToolChoice};

pub(crate) fn request_body(req: &ChatRequest) -> Value {
    let mut body = Map::new();
    body.insert("model".into(), json!(req.model));
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| message(m, req.preserve_reasoning))
        .collect();
    body.insert("messages".into(), json!(messages));
    body.insert("stream".into(), json!(true));
    body.insert("stream_options".into(), json!({ "include_usage": true }));
    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({ "type": "function", "function": {
                    "name": t.name, "description": t.description, "parameters": t.parameters } })
            })
            .collect();
        body.insert("tools".into(), json!(tools));
        let choice = match &req.tool_choice {
            ToolChoice::Auto => json!("auto"),
            ToolChoice::None => json!("none"),
            ToolChoice::Required => json!("required"),
            ToolChoice::Function(name) => {
                json!({ "type": "function", "function": { "name": name } })
            }
        };
        body.insert("tool_choice".into(), choice);
        if let Some(p) = req.parallel_tool_calls {
            body.insert("parallel_tool_calls".into(), json!(p));
        }
    }
    if let Some(t) = req.temperature {
        body.insert("temperature".into(), f32_json(t));
    }
    if let Some(p) = req.top_p {
        body.insert("top_p".into(), f32_json(p));
    }
    if let Some(k) = req.top_k {
        body.insert("top_k".into(), json!(k));
    }
    if let Some(n) = req.max_tokens {
        body.insert("max_tokens".into(), json!(n));
    }
    reasoning(&req.reasoning, &mut body);
    body.extend(req.extra.clone());
    Value::Object(body)
}

/// The thinking fields of one request for its reasoning kind (providers.md §4.6). An
/// `Anthropic` request on this dialect sends nothing (that kind belongs to `anthropic.rs`).
fn reasoning(r: &crate::ReasoningRequest, body: &mut Map<String, Value>) {
    use crate::ReasoningKind as K;
    let toggle = |body: &mut Map<String, Value>| {
        if let Some(on) = r.on {
            body.insert(
                "chat_template_kwargs".into(),
                json!({ "enable_thinking": on }),
            );
        }
    };
    match r.kind {
        K::Nemotron => {
            toggle(body);
            if let Some(b) = r.budget {
                body.insert("reasoning_budget".into(), json!(b));
            }
        }
        K::Toggle => toggle(body),
        K::Effort => {
            if let Some(e) = r.effort {
                body.insert("reasoning_effort".into(), json!(e.as_str()));
            }
        }
        K::OpenRouter => {
            if let Some(e) = r.effort {
                body.insert("reasoning".into(), json!({ "effort": e.as_str() }));
            }
        }
        K::None | K::Anthropic => {}
    }
}

fn message(m: &Message, preserve_reasoning: bool) -> Value {
    match m {
        Message::System { content } => json!({ "role": "system", "content": content }),
        Message::User { content, .. } => json!({ "role": "user", "content": content }),
        Message::Assistant {
            content,
            reasoning,
            tool_calls,
        } => {
            let mut v = json!({ "role": "assistant", "content": content });
            if !tool_calls.is_empty() {
                v["tool_calls"] = tool_calls
                    .iter()
                    .map(|c| {
                        json!({ "id": c.id, "type": "function",
                                "function": { "name": c.name, "arguments": c.arguments } })
                    })
                    .collect();
            }
            if let (true, Some(r)) = (preserve_reasoning, reasoning) {
                v["reasoning_content"] = json!(r);
            }
            v
        }
        // `is_error` and `metadata` are display data, never sent (UI9).
        Message::Tool {
            tool_call_id,
            content,
            ..
        } => json!({ "role": "tool", "tool_call_id": tool_call_id, "content": content }),
    }
}

/// `0.95f32` widened to f64 is 0.949999988…; go through the shortest decimal form instead.
fn f32_json(x: f32) -> Value {
    x.to_string()
        .parse::<f64>()
        .map_or(Value::Null, Value::from)
}
