//! The relay's request-body hygiene, ported from `admission.py` of the hermes-agent plugin
//! `claude-subscription-directsdk` (MIT, Copyright (c) 2026 Nous Research and contributors; see
//! THIRD-PARTY-LICENSES.md). Each function takes native's request body and returns it unchanged
//! when its shape is unexpected (fail open), so a CLI that reshapes its requests costs an
//! uncached tail, never a failed turn.

use serde_json::{Map, Value};

const UNCACHEABLE: &[&str] = &["thinking", "redacted_thinking"];
/// Anthropic's cache lookup walks back at most this many blocks from a breakpoint.
const LOOKBACK: usize = 20;
/// Anthropic allows this many breakpoints across tools, system and messages.
const MAX_BREAKPOINTS: usize = 4;
const CC: &str = "cache_control";

fn plain(block: &Value) -> Value {
    match block {
        Value::Object(m) => {
            let mut m = m.clone();
            m.remove(CC);
            Value::Object(m)
        }
        v => v.clone(),
    }
}

fn plains(blocks: &[Value]) -> Vec<Value> {
    blocks.iter().map(plain).collect()
}

fn kind(block: &Value) -> Option<&str> {
    block.get("type").and_then(Value::as_str)
}

fn uncacheable(block: &Value) -> bool {
    kind(block).is_some_and(|k| UNCACHEABLE.contains(&k))
}

/// A text block with only `type`, `text` and an optional `cache_control`.
fn plain_text(block: &Value) -> bool {
    block.as_object().is_some_and(|m| {
        m.get("type").and_then(Value::as_str) == Some("text")
            && m.keys().all(|k| matches!(k.as_str(), "type" | "text" | CC))
    })
}

fn set_default_mark(block: &mut Value, mark: Value) {
    if let Some(m) = block.as_object_mut() {
        m.entry(CC).or_insert(mark);
    }
}

fn encode(body: &Value) -> Vec<u8> {
    serde_json::to_vec(body).unwrap_or_default()
}

/// Every `cache_control` in `value`, nested ones included.
fn breakpoints(value: &Value) -> usize {
    match value {
        Value::Object(m) => {
            usize::from(m.contains_key(CC))
                + m.iter()
                    .filter(|(k, _)| *k != CC)
                    .map(|(_, v)| breakpoints(v))
                    .sum::<usize>()
        }
        Value::Array(items) => items.iter().map(breakpoints).sum(),
        _ => 0,
    }
}

fn role(m: &Value) -> Option<&str> {
    m.get("role").and_then(Value::as_str)
}

fn content_list(m: &Value) -> Option<&Vec<Value>> {
    m.get("content").and_then(Value::as_array)
}

/// Positions `k` where `blocks[k..k+frame.len()]` equals `frame` ignoring cache marks.
fn hits(blocks: &[Value], frame: &[Value]) -> Vec<usize> {
    if frame.len() > blocks.len() {
        return Vec::new();
    }
    let want = plains(frame);
    (0..=blocks.len() - frame.len())
        .filter(|&k| plains(&blocks[k..k + frame.len()]) == want)
        .collect()
}

/// Drop the plain text native prepends to the conversation's first user turn (#77, #195).
fn frame_first(messages: &mut [Value], queried: &[Value]) -> bool {
    if messages.iter().any(|m| role(m) == Some("assistant")) {
        return false;
    }
    let Some(first) = messages.iter_mut().find(|m| role(m) == Some("user")) else {
        return false;
    };
    let Some(content) = first.get_mut("content").and_then(Value::as_array_mut) else {
        return false;
    };
    if queried.is_empty() || content.len() <= queried.len() {
        return false;
    }
    let starts = hits(content, queried);
    let [k] = starts[..] else { return false };
    if k == 0 || !content[..k].iter().all(plain_text) {
        return false;
    }
    let mark = content[..k].iter().find_map(|b| b.get(CC).cloned());
    content.drain(..k);
    if let Some(mark) = mark {
        set_default_mark(&mut content[0], mark);
    }
    true
}

/// Native's date line, bare or in a system-reminder (`admission.py::_DATE_LINE`).
fn date_line(text: &str) -> bool {
    let text = text.strip_prefix("<system-reminder>\n").unwrap_or(text);
    let text = text.strip_suffix("\n</system-reminder>").unwrap_or(text);
    let Some(date) = text
        .strip_prefix("Today's date is ")
        .and_then(|t| t.strip_suffix('.'))
    else {
        return false;
    };
    let b = date.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

/// The text of the environment message's last block (`env` is a string or a block list).
fn env_target_text(env: &Value) -> Option<String> {
    match env.get("content")? {
        Value::String(s) => Some(s.clone()),
        Value::Array(list) => {
            let last = list.last()?;
            (kind(last) == Some("text"))
                .then(|| last.get("text").and_then(Value::as_str).map(str::to_owned))
                .flatten()
        }
        _ => None,
    }
}

fn append_env_text(env: &mut Value, line: &str) {
    match env.get_mut("content") {
        Some(Value::String(s)) => s.push_str(line),
        Some(Value::Array(list)) => {
            if let Some(Value::String(t)) = list.last_mut().and_then(|b| b.get_mut("text")) {
                t.push_str(line);
            }
        }
        _ => {}
    }
}

fn shape_ok(messages: &[Value]) -> bool {
    messages.iter().all(|m| {
        let Some(content) = m.get("content") else {
            return false;
        };
        let role_ok = matches!(role(m), Some("system" | "user" | "assistant"));
        let blocks_ok = match content {
            Value::String(_) => true,
            Value::Array(list) => list.iter().all(|b| {
                b.is_object()
                    && kind(b).is_some()
                    && (kind(b) != Some("text") || b.get("text").is_some_and(Value::is_string))
            }),
            _ => false,
        };
        role_ok && blocks_ok
    })
}

/// Keep native's per-request context in the prefix later per-call requests replay (#40, #36):
/// return a trailing date line to the environment message, and drop plain-text reminders before
/// the newest queried user frame after an assistant turn.
pub fn stable_request_context(payload: Vec<u8>, queried: &[Value]) -> Vec<u8> {
    let Ok(mut body) = serde_json::from_slice::<Value>(&payload) else {
        return payload;
    };
    let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else {
        return payload;
    };
    if !messages.iter().all(Value::is_object) || !shape_ok(messages) {
        return payload;
    }
    let mut changed = false;
    let n = messages.len();
    let env = (n > 0)
        .then(|| {
            messages[..n - 1]
                .iter()
                .position(|m| role(m) == Some("system"))
        })
        .flatten();
    if let Some(env_i) = env {
        let last = &messages[n - 1];
        let content = last.get("content").cloned().unwrap_or(Value::Null);
        let tail = match &content {
            Value::String(s) => Some(serde_json::json!({"type": "text", "text": s})),
            Value::Array(list) if list.len() == 1 => Some(list[0].clone()),
            _ => None,
        };
        let tail_text = tail
            .as_ref()
            .filter(|t| kind(t) == Some("text"))
            .and_then(|t| t.get("text").and_then(Value::as_str))
            .map(str::to_owned);
        let first_text = content
            .as_array()
            .filter(|l| l.len() > 1)
            .map(|l| &l[0])
            .filter(|b| kind(b) == Some("text"))
            .and_then(|b| b.get("text").and_then(Value::as_str))
            .map(str::to_owned);
        if role(last) == Some("system")
            && let Some(text) = tail_text.filter(|t| date_line(t))
        {
            let target = env_target_text(&messages[env_i]);
            if target.is_some_and(|t| !t.ends_with(&text)) {
                append_env_text(&mut messages[env_i], &format!("\n\n{text}"));
                let mark = tail
                    .as_ref()
                    .and_then(|t| t.get(CC))
                    .or_else(|| messages[n - 1].get(CC))
                    .cloned();
                messages.pop();
                if let (Some(mark), Some(prev)) = (
                    mark,
                    messages
                        .last_mut()
                        .and_then(|m| m.get_mut("content"))
                        .and_then(Value::as_array_mut)
                        .and_then(|l| l.last_mut()),
                ) {
                    set_default_mark(prev, mark);
                }
                changed = true;
            }
        } else if role(last) == Some("system")
            && let Some(text) = first_text.filter(|t| date_line(t))
        {
            // Native 2.1.311 on Fable sends the date first in the trailing per-step message.
            let target = env_target_text(&messages[env_i]);
            if target.is_some_and(|t| !t.ends_with(&text)) {
                append_env_text(&mut messages[env_i], &format!("\n\n{text}"));
                let date_block = messages[n - 1]["content"]
                    .as_array_mut()
                    .map(|l| l.remove(0));
                let mark = date_block.and_then(|b| b.get(CC).cloned());
                if n > 1
                    && let (Some(mark), Some(prev)) = (
                        mark,
                        messages[n - 2]
                            .get_mut("content")
                            .and_then(Value::as_array_mut)
                            .and_then(|l| l.last_mut()),
                    )
                {
                    set_default_mark(prev, mark);
                }
                changed = true;
            }
        }
    }
    let any_assistant = messages.iter().any(|m| role(m) == Some("assistant"));
    if !queried.is_empty()
        && queried.iter().any(|b| kind(b) != Some("tool_result"))
        && any_assistant
        && let Some(newest) = messages.iter_mut().rev().find(|m| role(m) == Some("user"))
        && let Some(blocks) = newest.get_mut("content").and_then(Value::as_array_mut)
    {
        let found = hits(blocks, queried);
        if let [k] = found[..]
            && k > 0
            && blocks[..k].iter().all(plain_text)
        {
            let mark = blocks[..k].iter().find_map(|b| b.get(CC).cloned());
            blocks.drain(..k);
            if let Some(mark) = mark {
                set_default_mark(&mut blocks[0], mark);
            }
            changed = true;
        }
    }
    if changed { encode(&body) } else { payload }
}

fn opens_turn(m: &Value) -> bool {
    role(m) == Some("user")
        && match m.get("content") {
            Some(Value::String(_)) => true,
            Some(Value::Array(list)) => list.iter().any(|b| kind(b) != Some("tool_result")),
            _ => false,
        }
}

/// Every marked block position `(message, block)` in message content lists.
fn marks(messages: &[Value]) -> Vec<(usize, usize)> {
    messages
        .iter()
        .enumerate()
        .filter_map(|(i, m)| content_list(m).map(|l| (i, l)))
        .flat_map(|(i, l)| {
            l.iter()
                .enumerate()
                .filter(|(_, b)| b.get(CC).is_some())
                .map(move |(k, _)| (i, k))
        })
        .collect()
}

fn block_mut(body: &mut Value, (i, k): (usize, usize)) -> Option<&mut Value> {
    body.get_mut("messages")?
        .get_mut(i)?
        .get_mut("content")?
        .get_mut(k)
}

/// Keep a breakpoint where the open turn's thinking starts, so the next turn still reads it
/// after a tool loop longer than the cache lookback (#122).
fn keep_turn_mark(body: &mut Value, last: usize, target: (usize, usize)) -> bool {
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    let Some(opening) = (0..last).rev().find(|&i| opens_turn(&messages[i])) else {
        return false;
    };
    let Some(thought) = (opening + 1..=last).find(|&i| {
        role(&messages[i]) == Some("assistant")
            && content_list(&messages[i]).is_some_and(|l| l.iter().any(uncacheable))
    }) else {
        return false;
    };
    let frame = (opening + 1..thought)
        .rev()
        .find(|&i| role(&messages[i]) == Some("user"))
        .unwrap_or(opening);
    let Some(content) = content_list(&messages[frame]) else {
        return false;
    };
    let Some(j) = (0..content.len())
        .rev()
        .find(|&k| content[k].is_object() && !uncacheable(&content[k]))
    else {
        return false;
    };
    if content[j].get(CC).is_some() || (frame, j) >= target {
        return false;
    }
    let span: usize = messages[frame..target.0]
        .iter()
        .map(|m| content_list(m).map_or(1, Vec::len))
        .sum();
    if span + target.1 < LOOKBACK + j {
        return false; // the recurring breakpoint's own lookback still reaches it
    }
    let later: Vec<(usize, usize)> = marks(&messages)
        .into_iter()
        .filter(|&p| (frame, j) < p)
        .collect();
    let Some(&first_later) = later.first() else {
        return false;
    };
    if breakpoints(body) < MAX_BREAKPOINTS {
        let mark = block_mut(body, first_later).and_then(|b| b.get(CC).cloned());
        if let (Some(mark), Some(b)) = (mark, block_mut(body, (frame, j))) {
            b[CC] = mark;
            return true;
        }
        return false;
    }
    let Some(&spare) = later.iter().find(|&&p| p < target) else {
        return false;
    };
    if block_mut(body, target).is_none_or(|b| b.get(CC).is_none()) {
        return false;
    }
    let mark = block_mut(body, spare)
        .and_then(Value::as_object_mut)
        .and_then(|m| m.remove(CC));
    match (mark, block_mut(body, (frame, j))) {
        (Some(mark), Some(b)) => {
            b[CC] = mark;
            true
        }
        _ => false,
    }
}

/// Keep the recurring message `cache_control` on content the next request replays unchanged
/// (#14, #33), folding later marks onto it, plus `frame_first` and `keep_turn_mark`.
pub fn pin_message_breakpoint(payload: Vec<u8>, queried: &[Value]) -> Vec<u8> {
    if queried.is_empty() {
        return payload;
    }
    let Ok(mut body) = serde_json::from_slice::<Value>(&payload) else {
        return payload;
    };
    let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else {
        return payload;
    };
    let reordered = frame_first(messages, queried);
    let messages = messages.clone();
    let blocks: Vec<(usize, usize)> = messages
        .iter()
        .enumerate()
        .filter_map(|(i, m)| content_list(m).map(|l| (i, l.len())))
        .flat_map(|(i, n)| (0..n).map(move |j| (i, j)))
        .collect();
    let marked = marks(&messages);
    if marked.is_empty() && !reordered {
        return payload;
    }
    let block = |(i, j): (usize, usize)| &messages[i]["content"][j];
    let last = messages.iter().rposition(|m| role(m) == Some("assistant"));
    let mut stable: Vec<(usize, usize)> = blocks
        .iter()
        .copied()
        .filter(|&(i, _)| last.is_some_and(|l| i <= l))
        .collect();
    let newest_i = last.map_or(0, |l| l + 1);
    if let Some(newest) = messages.get(newest_i)
        && role(newest) == Some("user")
        && let Some(content) = content_list(newest)
    {
        let prefix = content
            .iter()
            .zip(queried)
            .take_while(|(sent, host)| plain(sent) == plain(host))
            .count();
        let rest_is_result = content
            .get(prefix)
            .is_some_and(|b| kind(b) == Some("tool_result"));
        if !rest_is_result {
            stable.extend((0..prefix).map(|j| (newest_i, j)));
        }
    }
    let target = stable
        .iter()
        .rev()
        .copied()
        .find(|&p| block(p).is_object() && !uncacheable(block(p)));
    let after: Vec<(usize, usize)> = match target {
        Some(t) => marked.iter().copied().filter(|&p| t < p).collect(),
        None => Vec::new(),
    };
    let folded = target.is_some() && !after.is_empty();
    if let (true, Some(t)) = (folded, target) {
        let mut moved = Vec::new();
        for p in &after {
            if let Some(m) = block_mut(&mut body, *p)
                .and_then(Value::as_object_mut)
                .and_then(|m| m.remove(CC))
            {
                moved.push(m);
            }
        }
        if let (Some(first), Some(b)) = (moved.into_iter().next(), block_mut(&mut body, t)) {
            set_default_mark(b, first);
        }
    }
    let turn = match (target, last) {
        (Some(t), Some(l)) => keep_turn_mark(&mut body, l, t),
        // No assistant yet: `last` is -1 in the original and no turn is open.
        _ => false,
    };
    if reordered || folded || turn {
        encode(&body)
    } else {
        payload
    }
}

/// Remove message cache marks from a tool-less one-shot: nothing replays it.
pub fn drop_message_breakpoints(payload: Vec<u8>) -> Vec<u8> {
    let Ok(mut body) = serde_json::from_slice::<Value>(&payload) else {
        return payload;
    };
    let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else {
        return payload;
    };
    let mut dropped = false;
    for m in messages.iter_mut() {
        if let Some(list) = m.get_mut("content").and_then(Value::as_array_mut) {
            for b in list.iter_mut().filter_map(Value::as_object_mut) {
                dropped |= b.remove(CC).is_some();
            }
        }
    }
    if dropped { encode(&body) } else { payload }
}

/// Ask the API to stream every tool's arguments as the model writes them: native sets this
/// only for a first-party base URL, and a held argument looks like a stall.
pub fn stream_tool_input(payload: Vec<u8>) -> Vec<u8> {
    let Ok(mut body) = serde_json::from_slice::<Value>(&payload) else {
        return payload;
    };
    let Some(tools) = body.get_mut("tools").and_then(Value::as_array_mut) else {
        return payload;
    };
    let mut changed = false;
    for tool in tools.iter_mut().filter_map(Value::as_object_mut) {
        if !tool.contains_key("eager_input_streaming") {
            tool.insert("eager_input_streaming".into(), Value::Bool(true));
            changed = true;
        }
    }
    if changed { encode(&body) } else { payload }
}

/// The native request could not be reconciled with Haecceity's tool results.
#[derive(Debug, PartialEq)]
pub struct Mismatch;

impl std::fmt::Display for Mismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Native request does not uniquely match Haecceity tool results")
    }
}

fn bare_text(b: &Value) -> bool {
    b.as_object().is_some_and(|m| {
        m.len() == 2
            && m.get("type").and_then(Value::as_str) == Some("text")
            && m.get("text").is_some_and(Value::is_string)
    })
}

fn joined(list: &[Value]) -> String {
    list.iter()
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .collect()
}

fn restore_content(sent: &Value, host: &Value) -> Result<Value, Mismatch> {
    if host.is_string() || sent.is_string() {
        let text = |v: &Value| match v {
            Value::String(s) => Some(s.clone()),
            Value::Array(l) if l.iter().all(bare_text) => Some(joined(l)),
            _ => None,
        };
        return match (text(sent), text(host)) {
            (Some(l), Some(r)) if l.starts_with(&r) => Ok(host.clone()),
            _ => Err(Mismatch),
        };
    }
    if let (Value::Array(s), Value::Array(h)) = (sent, host) {
        return restore_sequence(s, h).map(Value::Array);
    }
    if sent == host {
        Ok(host.clone())
    } else {
        Err(Mismatch)
    }
}

fn restore_block(sent: &Value, host: &Value) -> Result<Value, Mismatch> {
    let (Some(s), Some(h)) = (sent.as_object(), host.as_object()) else {
        return Err(Mismatch);
    };
    let mut restored = h.clone();
    if kind(host) == Some("tool_result") {
        let error = |m: &Map<String, Value>| match m.get("is_error") {
            None => Some(false),
            Some(Value::Bool(b)) => Some(*b),
            Some(_) => None,
        };
        match (error(s), error(h)) {
            (Some(a), Some(b)) if a == b => {}
            _ => return Err(Mismatch),
        }
        let rest = |m: &Map<String, Value>| -> Map<String, Value> {
            m.iter()
                .filter(|(k, _)| !matches!(k.as_str(), "content" | "is_error" | CC))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        if rest(s) != rest(h) || s.contains_key("content") != h.contains_key("content") {
            return Err(Mismatch);
        }
        if let (Some(sc), Some(hc)) = (s.get("content"), h.get("content")) {
            restored.insert("content".into(), restore_content(sc, hc)?);
        }
    } else if plain(sent) != plain(host) {
        return Err(Mismatch);
    }
    if let Some(mark) = s.get(CC) {
        if h.get(CC).is_some_and(|m| m != mark) {
            return Err(Mismatch);
        }
        restored.insert(CC.into(), mark.clone());
    }
    Ok(Value::Object(restored))
}

fn restore_sequence(sent: &[Value], host: &[Value]) -> Result<Vec<Value>, Mismatch> {
    let mut restored = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < host.len() {
        if j >= sent.len() {
            return Err(Mismatch);
        }
        if bare_text(&host[i]) && bare_text(&sent[j]) {
            let mut he = i + 1;
            while he < host.len() && bare_text(&host[he]) {
                he += 1;
            }
            let mut se = j + 1;
            while se < sent.len() && bare_text(&sent[se]) {
                se += 1;
            }
            let original = joined(&host[i..he]);
            let actual = joined(&sent[j..se]);
            // Extensions before a protected host block are insertions, not suffixes.
            let ok = if he == host.len() {
                actual.starts_with(&original)
            } else {
                actual == original
            };
            if !ok {
                return Err(Mismatch);
            }
            restored.extend_from_slice(&host[i..he]);
            (i, j) = (he, se);
        } else {
            restored.push(restore_block(&sent[j], &host[i])?);
            i += 1;
            j += 1;
        }
    }
    if sent[j..].iter().any(|b| !bare_text(b)) {
        return Err(Mismatch);
    }
    Ok(restored)
}

/// Restore Haecceity's tool-result frame where native's request matches it unambiguously, so a
/// native reminder cannot masquerade as tool output. `Err` leaves the payload as native built it.
pub fn restore_queried_turn(payload: Vec<u8>, queried: &[Value]) -> Result<Vec<u8>, Mismatch> {
    if !queried.iter().any(|b| kind(b) == Some("tool_result")) {
        return Ok(payload);
    }
    let mut body: Value = serde_json::from_slice(&payload).map_err(|_| Mismatch)?;
    let messages = body
        .get_mut("messages")
        .and_then(Value::as_array_mut)
        .ok_or(Mismatch)?;
    let newest_i = messages
        .iter()
        .rposition(|m| role(m) == Some("assistant"))
        .map_or(0, |l| l + 1);
    let newest = messages.get_mut(newest_i).ok_or(Mismatch)?;
    if role(newest) != Some("user") {
        return Err(Mismatch);
    }
    let native = newest
        .get("content")
        .and_then(Value::as_array)
        .ok_or(Mismatch)?
        .clone();
    let ids = |list: &[Value]| -> Vec<Value> {
        list.iter()
            .filter(|b| kind(b) == Some("tool_result"))
            .map(|b| b.get("tool_use_id").cloned().unwrap_or(Value::Null))
            .collect()
    };
    let result_ids = ids(queried);
    let unique: std::collections::BTreeSet<String> =
        result_ids.iter().map(Value::to_string).collect();
    if result_ids
        .iter()
        .any(|id| id.as_str().is_none_or(str::is_empty))
        || unique.len() != result_ids.len()
        || ids(&native) != result_ids
    {
        return Err(Mismatch);
    }
    let restored = restore_sequence(&native, queried)?;
    if native == restored {
        return Ok(payload);
    }
    newest["content"] = Value::Array(restored);
    Ok(encode(&body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(f: impl Fn(Vec<u8>) -> Vec<u8>, body: Value) -> Value {
        serde_json::from_slice(&f(serde_json::to_vec(&body).unwrap())).unwrap()
    }

    #[test]
    fn date_line_moves_into_the_environment_message() {
        let queried = [json!({"type": "text", "text": "go"})];
        let body = json!({"messages": [
            {"role": "system", "content": "env"},
            {"role": "user", "content": [{"type": "text", "text": "go", "cache_control": {"type": "ephemeral"}}]},
            {"role": "system", "content": "Today's date is 2026-12-16."},
        ]});
        let out = run(|p| stable_request_context(p, &queried), body);
        assert_eq!(
            out["messages"][0]["content"],
            "env\n\nToday's date is 2026-12-16."
        );
        assert_eq!(out["messages"].as_array().unwrap().len(), 2);
        assert!(date_line(
            "<system-reminder>\nToday's date is 2026-01-02.\n</system-reminder>"
        ));
        assert!(!date_line("Today's date is 2026-1-02."));
    }

    #[test]
    fn reminders_before_a_later_turn_are_dropped() {
        let queried = [json!({"type": "text", "text": "next"})];
        let body = json!({"messages": [
            {"role": "user", "content": [{"type": "text", "text": "first"}]},
            {"role": "assistant", "content": [{"type": "text", "text": "ok"}]},
            {"role": "user", "content": [
                {"type": "text", "text": "<system-reminder>email</system-reminder>", "cache_control": {"type": "ephemeral"}},
                {"type": "text", "text": "next"}]},
        ]});
        let out = run(|p| stable_request_context(p, &queried), body);
        assert_eq!(
            out["messages"][2]["content"],
            json!([{"type": "text", "text": "next", "cache_control": {"type": "ephemeral"}}])
        );
    }

    #[test]
    fn opening_turn_drops_native_context_and_marks_fold() {
        let queried = [json!({"type": "text", "text": "go"})];
        let body = json!({"messages": [
            {"role": "user", "content": [
                {"type": "text", "text": "<system-reminder>ctx</system-reminder>"},
                {"type": "text", "text": "go", "cache_control": {"type": "ephemeral", "ttl": "1h"}}]},
        ]});
        let out = run(|p| pin_message_breakpoint(p, &queried), body);
        assert_eq!(
            out["messages"][0]["content"],
            json!([{"type": "text", "text": "go", "cache_control": {"type": "ephemeral", "ttl": "1h"}}])
        );
        // A trailing system mark after the replayed span folds onto the span's last block.
        let queried = [json!({"type": "tool_result", "tool_use_id": "t1", "content": "r"})];
        let body = json!({"messages": [
            {"role": "user", "content": [{"type": "text", "text": "go"}]},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "x", "input": {}, "cache_control": {"type": "ephemeral"}}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": "r"}]},
            {"role": "system", "content": [{"type": "text", "text": "step", "cache_control": {"type": "ephemeral"}}]},
        ]});
        let out = run(|p| pin_message_breakpoint(p, &queried), body);
        // Native's mark inside the replayed span stays; the trailing one folds onto the result.
        assert_eq!(breakpoints(&out), 2, "{out}");
        assert!(out["messages"][2]["content"][0].get(CC).is_some());
        assert!(out["messages"][3]["content"][0].get(CC).is_none());
    }

    #[test]
    fn tool_results_are_restored_or_left_alone() {
        let queried = [json!({"type": "tool_result", "tool_use_id": "t1", "content": "exact"})];
        let body = |content: Value| {
            serde_json::to_vec(&json!({"messages": [
                {"role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "x", "input": {}}]},
                {"role": "user", "content": content},
            ]}))
            .unwrap()
        };
        // Native split the text into a block list: restored to Haecceity's string.
        let sent = body(
            json!([{"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "exact"}]},
                               {"type": "text", "text": "reminder"}]),
        );
        let out: Value =
            serde_json::from_slice(&restore_queried_turn(sent, &queried).unwrap()).unwrap();
        assert_eq!(out["messages"][1]["content"], json!(queried));
        // Changed identity: refused, the caller forwards native's frame.
        let sent = body(json!([{"type": "tool_result", "tool_use_id": "t2", "content": "exact"}]));
        assert_eq!(restore_queried_turn(sent, &queried), Err(Mismatch));
    }

    #[test]
    fn one_shot_marks_go_and_tools_stream() {
        let out = run(
            drop_message_breakpoints,
            json!({"messages": [{"role": "user", "content": [{"type": "text", "text": "t", "cache_control": {}}]}]}),
        );
        assert_eq!(breakpoints(&out), 0);
        let out = run(
            stream_tool_input,
            json!({"tools": [{"name": "a"}, {"name": "b", "eager_input_streaming": false}]}),
        );
        assert_eq!(out["tools"][0]["eager_input_streaming"], true);
        assert_eq!(out["tools"][1]["eager_input_streaming"], false);
    }
}
