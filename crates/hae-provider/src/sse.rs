//! SSE chunk decoding, tool-call accumulation and the idle watchdog (nemotron.md §2, §3).

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use eventsource_stream::Eventsource;
use futures::StreamExt;
use futures::stream::BoxStream;
use hae_protocol::{FinishReason, ToolCall, Usage};
use serde::Deserialize;

use crate::{EventStream, ProviderError, ProviderEvent};

// Wire types: every field optional, explicit `null`s are common.
#[derive(Deserialize)]
struct Chunk {
    choices: Option<Vec<Choice>>,
    usage: Option<WireUsage>,
    /// An error sent inside a 200 stream (H11).
    error: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Choice {
    delta: Option<Delta>,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct Delta {
    content: Option<String>,
    reasoning_content: Option<String>,
    /// OpenRouter, newer Ollama and some vLLM options name it `reasoning` (PV3).
    reasoning: Option<serde_json::Value>,
    tool_calls: Option<Vec<ToolCallDelta>>,
}

#[derive(Deserialize)]
struct ToolCallDelta {
    index: Option<usize>,
    id: Option<String>,
    function: Option<FunctionDelta>,
}

#[derive(Deserialize)]
struct FunctionDelta {
    name: Option<String>,
    arguments: Option<String>,
}

#[derive(Deserialize)]
struct WireUsage {
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
    total_tokens: Option<u64>,
    /// A `Value`: a server's odd shape here must not fail the chunk.
    prompt_tokens_details: Option<serde_json::Value>,
    completion_tokens_details: Option<CompletionDetails>,
}

#[derive(Deserialize)]
struct CompletionDetails {
    reasoning_tokens: Option<u64>,
}

const THOUGHT_OPEN: &str = "<|channel>thought";
const THOUGHT_CLOSE: &str = "<channel|>";

/// Routes `content` between `<|channel>thought` and `<channel|>` to reasoning (T9-002). A marker
/// split across chunks is held back until it can be decided, so the concatenated output equals
/// the unsplit stream.
///
/// Bolt can also send a thought with only `<channel|>` (T11-001). For those models the start of
/// the message is held in `unmarked` until a marker or a tool call decides it. Other models
/// never hold, so their text streams per chunk.
struct ThoughtSplitter {
    /// The opener and close markers: Bolt's by default, `<think>`/`</think>` when asked.
    open: &'static str,
    close: &'static str,
    in_thought: bool,
    held: String,
    /// `Some` while a message with `hold_unmarked` has seen no marker and no tool call yet.
    unmarked: Option<String>,
}

impl Default for ThoughtSplitter {
    fn default() -> Self {
        Self {
            open: THOUGHT_OPEN,
            close: THOUGHT_CLOSE,
            in_thought: false,
            held: String::new(),
            unmarked: None,
        }
    }
}

impl ThoughtSplitter {
    fn new(hold_unmarked: bool) -> Self {
        Self {
            unmarked: hold_unmarked.then(String::new),
            ..Self::default()
        }
    }

    fn push(&mut self, chunk: &str, out: &mut VecDeque<ProviderEvent>) {
        let Some(mut pending) = self.unmarked.take() else {
            return self.route(chunk, out);
        };
        pending.push_str(chunk);
        let open = pending.find(self.open);
        let close = pending.find(self.close);
        match (open, close) {
            // Nothing decides the message yet.
            (None, None) => self.unmarked = Some(pending),
            // An opener comes first, so the existing opener handling applies to all of it.
            (Some(_), None) => self.route(&pending, out),
            (Some(o), Some(c)) if o < c => self.route(&pending, out),
            // A lone close: everything before it was thinking.
            (_, Some(c)) => {
                if c > 0 {
                    out.push_back(ProviderEvent::ReasoningDelta(pending[..c].to_owned()));
                }
                self.route(&pending[c + self.close.len()..], out);
            }
        }
    }

    /// A tool call started, so the held text was not a thought: it is plain text.
    fn flush_unmarked(&mut self, out: &mut VecDeque<ProviderEvent>) {
        if let Some(text) = self.unmarked.take().filter(|t| !t.is_empty()) {
            out.push_back(ProviderEvent::TextDelta(text));
        }
    }

    /// Opener/close routing once the message is decided.
    fn route(&mut self, chunk: &str, out: &mut VecDeque<ProviderEvent>) {
        self.held.push_str(chunk);
        loop {
            let marker = if self.in_thought {
                self.close
            } else {
                self.open
            };
            match self.held.find(marker) {
                Some(at) => {
                    let rest = self.held.split_off(at + marker.len());
                    self.held.truncate(at);
                    self.emit_held(out);
                    self.held = rest;
                    self.in_thought = !self.in_thought;
                }
                None => {
                    // The marker is ASCII, so a split point inside it is a char boundary.
                    let keep = (1..marker.len())
                        .rev()
                        .find(|&k| self.held.ends_with(&marker[..k]))
                        .unwrap_or(0);
                    let rest = self.held.split_off(self.held.len() - keep);
                    self.emit_held(out);
                    self.held = rest;
                    return;
                }
            }
        }
    }

    /// End of stream: an unterminated block is all reasoning, and a held prefix is plain text.
    fn finish(&mut self, out: &mut VecDeque<ProviderEvent>) {
        self.flush_unmarked(out);
        self.emit_held(out);
    }

    fn emit_held(&mut self, out: &mut VecDeque<ProviderEvent>) {
        let text = std::mem::take(&mut self.held);
        if text.is_empty() {
            return;
        }
        out.push_back(if self.in_thought {
            ProviderEvent::ReasoningDelta(text)
        } else {
            ProviderEvent::TextDelta(text)
        });
    }
}

/// Turns `data:` payloads into events; holds what is only emitted at the end.
#[derive(Default)]
struct Accumulator {
    calls: BTreeMap<usize, ToolCall>,
    usage: Option<Usage>,
    finish: Option<FinishReason>,
    thoughts: ThoughtSplitter,
    /// The requested id, for a `ModelUnavailable` from an in-stream error.
    model: String,
}

impl Accumulator {
    #[cfg(test)]
    fn new(hold_unmarked: bool) -> Self {
        Self::with_markers(hold_unmarked, false)
    }

    /// `think_tags`: split `<think>…</think>` instead of Bolt's markers.
    fn with_markers(hold_unmarked: bool, think_tags: bool) -> Self {
        let mut thoughts = ThoughtSplitter::new(hold_unmarked);
        if think_tags {
            (thoughts.open, thoughts.close) = ("<think>", "</think>");
        }
        Self {
            thoughts,
            ..Self::default()
        }
    }

    fn feed(&mut self, data: &str, out: &mut VecDeque<ProviderEvent>) -> Result<(), ProviderError> {
        let chunk: Chunk =
            serde_json::from_str(data).map_err(|e| ProviderError::Decode(e.to_string()))?;
        if let Some(error) = chunk.error.filter(|e| !e.is_null()) {
            return Err(ProviderError::from_stream_error(&error, &self.model));
        }
        for choice in chunk.choices.unwrap_or_default() {
            if let Some(delta) = choice.delta {
                let named = delta.reasoning.and_then(|r| match r {
                    serde_json::Value::String(s) => Some(s),
                    _ => None,
                });
                for r in [delta.reasoning_content, named].into_iter().flatten() {
                    if !r.is_empty() {
                        out.push_back(ProviderEvent::ReasoningDelta(r));
                    }
                }
                if let Some(c) = delta.content.filter(|s| !s.is_empty()) {
                    self.thoughts.push(&c, out);
                }
                let calls = delta.tool_calls.unwrap_or_default();
                if !calls.is_empty() {
                    self.thoughts.flush_unmarked(out);
                }
                for (pos, tc) in calls.into_iter().enumerate() {
                    let call = self
                        .calls
                        .entry(tc.index.unwrap_or(pos))
                        .or_insert_with(|| ToolCall {
                            id: String::new(),
                            name: String::new(),
                            arguments: String::new(),
                        });
                    if let Some(id) = tc.id.filter(|_| call.id.is_empty()) {
                        call.id = id;
                    }
                    if let Some(f) = tc.function {
                        if let Some(name) = f.name.filter(|_| call.name.is_empty()) {
                            call.name = name;
                        }
                        call.arguments.push_str(&f.arguments.unwrap_or_default());
                    }
                }
            }
            if let Some(reason) = choice.finish_reason {
                self.finish = Some(match reason.as_str() {
                    "stop" => FinishReason::Stop,
                    "tool_calls" => FinishReason::ToolCalls,
                    "length" => FinishReason::Length,
                    "content_filter" => FinishReason::ContentFilter,
                    _ => FinishReason::Unknown,
                });
            }
        }
        if let Some(u) = chunk.usage {
            let prompt_tokens = u.prompt_tokens.unwrap_or(0);
            self.usage = Some(Usage {
                prompt_tokens,
                completion_tokens: u.completion_tokens.unwrap_or(0),
                reasoning_tokens: u
                    .completion_tokens_details
                    .and_then(|d| d.reasoning_tokens)
                    .unwrap_or(0),
                total_tokens: u.total_tokens.unwrap_or(0),
                // A part of `prompt_tokens`, so never more than it.
                cached_tokens: u
                    .prompt_tokens_details
                    .and_then(|d| d.get("cached_tokens")?.as_u64())
                    .unwrap_or(0)
                    .min(prompt_tokens),
            });
        }
        Ok(())
    }

    fn finish(&mut self, out: &mut VecDeque<ProviderEvent>) {
        self.thoughts.finish(out);
        out.extend(
            std::mem::take(&mut self.calls)
                .into_values()
                .map(ProviderEvent::ToolCall),
        );
        out.extend(self.usage.take().map(ProviderEvent::Usage));
        out.push_back(ProviderEvent::Finish(
            self.finish.unwrap_or(FinishReason::Unknown),
        ));
    }
}

struct State {
    sse: BoxStream<'static, Result<eventsource_stream::Event, String>>,
    idle: Duration,
    acc: Accumulator,
    pending: VecDeque<ProviderEvent>,
    done: bool,
}

/// Normalised event stream over a successful (2xx) streaming response.
///
/// Text is held at the start of a message only for models whose table entry says they do not
/// stream `reasoning_content` (T11-001). Unknown models are not held.
pub(crate) fn event_stream(
    response: reqwest::Response,
    idle: Duration,
    model: &str,
    think_tags: bool,
) -> EventStream {
    let sse = response
        .bytes_stream()
        .eventsource()
        .map(|r| r.map_err(|e| e.to_string()))
        .boxed();
    // The client does not know its provider id; the built-in Bolt profile is keyed by the id.
    let hold_unmarked = crate::profile::builtin(hae_config::DEFAULT_PROVIDER, model)
        .and_then(|p| p.thought_markers)
        .unwrap_or(false);
    let state = State {
        sse,
        idle,
        acc: Accumulator {
            model: model.to_owned(),
            ..Accumulator::with_markers(hold_unmarked, think_tags)
        },
        pending: VecDeque::new(),
        done: false,
    };
    futures::stream::unfold(state, |mut st| async move {
        loop {
            if let Some(ev) = st.pending.pop_front() {
                return Some((Ok(ev), st));
            }
            if st.done {
                return None;
            }
            let err = match tokio::time::timeout(st.idle, st.sse.next()).await {
                Err(_) => ProviderError::StreamIdle {
                    ms: st.idle.as_millis() as u64,
                },
                Ok(Some(Err(e))) => ProviderError::Transport(e),
                Ok(None) => {
                    st.done = true;
                    st.acc.finish(&mut st.pending);
                    continue;
                }
                Ok(Some(Ok(event))) if event.data.trim() == "[DONE]" => {
                    st.done = true;
                    st.acc.finish(&mut st.pending);
                    continue;
                }
                Ok(Some(Ok(event))) => match st.acc.feed(&event.data, &mut st.pending) {
                    Ok(()) => continue,
                    Err(e) => e,
                },
            };
            // Errors end the stream; already-decoded deltas are dropped with it.
            st.done = true;
            st.pending.clear();
            return Some((Err(err), st));
        }
    })
    .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feed each piece as one content delta, end the stream, and return (reasoning, text, all).
    fn run(pieces: &[&str]) -> (String, String, Vec<ProviderEvent>) {
        run_with(false, pieces)
    }

    /// As [`run`], for a model that does (`true`, Bolt) or does not (`false`) hold unmarked text.
    fn run_with(hold_unmarked: bool, pieces: &[&str]) -> (String, String, Vec<ProviderEvent>) {
        let mut acc = Accumulator::new(hold_unmarked);
        let mut out = VecDeque::new();
        for piece in pieces {
            let data = serde_json::json!({"choices": [{"delta": {"content": piece}}]}).to_string();
            acc.feed(&data, &mut out).unwrap();
        }
        acc.finish(&mut out);
        let (mut reasoning, mut text) = (String::new(), String::new());
        for ev in &out {
            match ev {
                ProviderEvent::ReasoningDelta(s) => reasoning.push_str(s),
                ProviderEvent::TextDelta(s) => text.push_str(s),
                _ => {}
            }
        }
        (reasoning, text, out.into_iter().collect())
    }

    const SAMPLE: &str = "Sure. <|channel>thought\nI'll edit `max_of`.<channel|>Done.";

    #[test]
    fn marker_split_at_every_byte_matches_unsplit() {
        let whole = run(&[SAMPLE]);
        assert_eq!(whole.0, "\nI'll edit `max_of`.");
        assert_eq!(whole.1, "Sure. Done.");
        for at in 0..=SAMPLE.len() {
            let (first, second) = SAMPLE.split_at(at);
            let split = run(&[first, second]);
            assert_eq!((&split.0, &split.1), (&whole.0, &whole.1), "split at {at}");
        }
        let bytes: Vec<String> = SAMPLE.bytes().map(|b| (b as char).to_string()).collect();
        let pieces: Vec<&str> = bytes.iter().map(String::as_str).collect();
        let one_byte = run(&pieces);
        assert_eq!((&one_byte.0, &one_byte.1), (&whole.0, &whole.1));
    }

    #[test]
    fn unterminated_block_is_reasoning_to_the_end() {
        let (reasoning, text, _) = run(&["Sure. <|channel>thought\nstill thinking <chan"]);
        assert_eq!(reasoning, "\nstill thinking <chan");
        assert_eq!(text, "Sure. ");
    }

    #[test]
    fn text_before_and_after_block_is_kept() {
        let (reasoning, text, _) = run(&["a <|channel>thought b<channel|> c"]);
        assert_eq!(reasoning, " b");
        assert_eq!(text, "a  c");
    }

    #[test]
    fn stream_without_markers_is_unchanged() {
        let plain = "a < b, <|channel>other, <chan and <| done";
        let (reasoning, text, events) = run(&["Hello ", "world"]);
        assert_eq!((reasoning.as_str(), text.as_str()), ("", "Hello world"));
        assert_eq!(
            events,
            vec![
                ProviderEvent::TextDelta("Hello ".into()),
                ProviderEvent::TextDelta("world".into()),
                ProviderEvent::Finish(FinishReason::Unknown),
            ]
        );
        // A trailing `<` is held for one chunk, so only the concatenated text is guaranteed.
        let (reasoning, text, _) = run(&["world <", "tag"]);
        assert_eq!((reasoning.as_str(), text.as_str()), ("", "world <tag"));
        let (reasoning, text, _) = run(&[plain]);
        assert_eq!((reasoning.as_str(), text.as_str()), ("", plain));
    }

    #[test]
    fn thought_only_stream_has_no_text() {
        let (reasoning, text, _) = run(&["<|channel>thought\nhmm<channel|>"]);
        assert_eq!(reasoning, "\nhmm");
        assert_eq!(text, "");
    }

    const CLOSE_ONLY: &str = "Let me check the tests.<channel|>Done.";

    #[test]
    fn close_only_block_is_reasoning_and_text_after_it_is_kept() {
        let (reasoning, text, _) =
            run_with(true, &["Let me", " check the tests.<chan", "nel|>Done."]);
        assert_eq!(reasoning, "Let me check the tests.");
        assert_eq!(text, "Done.");
        // A thought with nothing after it is an empty answer: no TextDelta at all.
        let (reasoning, text, events) = run_with(true, &["Let me think.<channel|>"]);
        assert_eq!((reasoning.as_str(), text.as_str()), ("Let me think.", ""));
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, ProviderEvent::TextDelta(_)))
        );
    }

    #[test]
    fn close_only_marker_split_at_every_byte_matches_unsplit() {
        let whole = run_with(true, &[CLOSE_ONLY]);
        assert_eq!(whole.0, "Let me check the tests.");
        assert_eq!(whole.1, "Done.");
        for at in 0..=CLOSE_ONLY.len() {
            let (first, second) = CLOSE_ONLY.split_at(at);
            let split = run_with(true, &[first, second]);
            assert_eq!((&split.0, &split.1), (&whole.0, &whole.1), "split at {at}");
        }
        let bytes: Vec<String> = CLOSE_ONLY
            .bytes()
            .map(|b| (b as char).to_string())
            .collect();
        let pieces: Vec<&str> = bytes.iter().map(String::as_str).collect();
        let one_byte = run_with(true, &pieces);
        assert_eq!((&one_byte.0, &one_byte.1), (&whole.0, &whole.1));
    }

    #[test]
    fn opener_block_is_unchanged_when_held() {
        let whole = run(&[SAMPLE]);
        for at in 0..=SAMPLE.len() {
            let (first, second) = SAMPLE.split_at(at);
            let split = run_with(true, &[first, second]);
            assert_eq!((&split.0, &split.1), (&whole.0, &whole.1), "split at {at}");
        }
    }

    #[test]
    fn message_without_marker_has_identical_text_when_held() {
        let (reasoning, text, events) = run_with(true, &["Hello ", "world"]);
        assert_eq!((reasoning.as_str(), text.as_str()), ("", "Hello world"));
        assert_eq!(
            events,
            vec![
                ProviderEvent::TextDelta("Hello world".into()),
                ProviderEvent::Finish(FinishReason::Unknown),
            ]
        );
        let plain = "a < b, <|channel>other, <chan and <| done";
        let (reasoning, text, _) = run_with(true, &[plain]);
        assert_eq!((reasoning.as_str(), text.as_str()), ("", plain));
        let (reasoning, text, _) = run_with(true, &["world <", "tag"]);
        assert_eq!((reasoning.as_str(), text.as_str()), ("", "world <tag"));
    }

    #[test]
    fn held_text_is_flushed_as_text_when_a_tool_call_starts() {
        let content = serde_json::json!({"choices": [{"delta": {"content": "Let me read it."}}]});
        let call = serde_json::json!({"choices": [{"delta": {"tool_calls": [
            {"index": 0, "id": "c1", "function": {"name": "read", "arguments": "{}"}}
        ]}}]});
        let mut acc = Accumulator::new(true);
        let mut out = VecDeque::new();
        acc.feed(&content.to_string(), &mut out).unwrap();
        assert!(out.is_empty(), "text is held until the message is decided");
        acc.feed(&call.to_string(), &mut out).unwrap();
        acc.finish(&mut out);
        assert_eq!(
            out.into_iter().collect::<Vec<_>>(),
            vec![
                ProviderEvent::TextDelta("Let me read it.".into()),
                ProviderEvent::ToolCall(ToolCall {
                    id: "c1".into(),
                    name: "read".into(),
                    arguments: "{}".into(),
                }),
                ProviderEvent::Finish(FinishReason::Unknown),
            ]
        );
    }
}
