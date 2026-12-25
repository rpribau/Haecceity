//! SSE decoding through the real HTTP client against local servers (ARCHITECTURE §9.1 1–5).

mod common;

use std::time::{Duration, Instant};

use common::*;
use futures::StreamExt;
use hae_protocol::{FinishReason, ToolCall, Usage};
use hae_provider::{Provider, ProviderError, ProviderEvent::*};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn sse_plain_stream() {
    let got = events(collect("ultra_plain.sse").await);
    assert_eq!(
        got,
        vec![
            ReasoningDelta("The".into()),
            ReasoningDelta(" user wants pong".into()),
            // Same delta carries both fields: reasoning first, then content.
            ReasoningDelta(".".into()),
            TextDelta("Pong".into()),
            Usage(Usage {
                prompt_tokens: 19,
                completion_tokens: 34,
                reasoning_tokens: 30,
                total_tokens: 53,
                cached_tokens: 0,
            }),
            Finish(FinishReason::Stop),
        ]
    );
}

#[tokio::test]
async fn sse_tool_calls() {
    let whole = events(collect("tool_calls_whole.sse").await);
    let fragmented = events(collect("tool_calls_fragmented.sse").await);
    assert_eq!(whole, fragmented);
    let calls: Vec<_> = whole
        .iter()
        .filter_map(|e| match e {
            ToolCall(c) => Some(c.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        calls,
        vec![
            ToolCall {
                id: "call-ef6db325-0000-4000-8000-000000000001".into(),
                name: "read_file".into(),
                arguments: r#"{"path":"src/main.rs"}"#.into(),
            },
            ToolCall {
                id: "call-5bebe935-0000-4000-8000-000000000002".into(),
                name: "get_weather".into(),
                arguments: r#"{"city":"Madrid"}"#.into(),
            },
        ]
    );
    assert!(
        !whole.iter().any(|e| matches!(e, TextDelta(_))),
        "empty content yields no TextDelta"
    );
    assert_eq!(whole.last(), Some(&Finish(FinishReason::ToolCalls)));
    // Tool calls come after the deltas and before Usage.
    assert!(matches!(whole[2], ToolCall(_)) && matches!(whole[4], Usage(_)));
}

#[tokio::test]
async fn sse_usage_chunk() {
    let got = events(collect("usage_chunk.sse").await);
    assert_eq!(
        got,
        vec![
            TextDelta("391".into()),
            Usage(Usage {
                prompt_tokens: 24,
                completion_tokens: 26,
                reasoning_tokens: 22,
                total_tokens: 50,
                cached_tokens: 0,
            }),
            Finish(FinishReason::Length),
        ]
    );
}

/// SUBAGENTS SA9 (§10): the prompt tokens a server says it read from its cache. The shapes are
/// OpenAI's and OpenRouter's (`cached_tokens` beside other keys), vLLM's default (`null`), and ones
/// no server should send, which must not fail the stream.
#[tokio::test]
async fn cached_prompt_tokens_are_read() {
    for (details, cached) in [
        (r#"{"cached_tokens":1024,"audio_tokens":0}"#, 1024),
        (r#"{"cached_tokens":1200,"cache_write_tokens":0}"#, 1200),
        ("null", 0),
        ("{}", 0),
        (r#"{"cached_tokens":null}"#, 0),
        (r#"{"cached_tokens":"many"}"#, 0),
        ("7", 0),
        // Never more than the prompt it is a part of.
        (r#"{"cached_tokens":999999}"#, 1300),
    ] {
        let body = format!(
            "data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"ok\"}},\"finish_reason\":\"stop\"}}]}}\n\n\
             data: {{\"choices\":[],\"usage\":{{\"prompt_tokens\":1300,\"completion_tokens\":5,\
             \"total_tokens\":1305,\"prompt_tokens_details\":{details}}}}}\n\ndata: [DONE]\n\n"
        );
        let got = events(collect_body(body).await);
        assert_eq!(
            got[1],
            Usage(Usage {
                prompt_tokens: 1300,
                completion_tokens: 5,
                reasoning_tokens: 0,
                total_tokens: 1305,
                cached_tokens: cached,
            }),
            "{details}"
        );
    }
}

#[tokio::test]
async fn sse_truncated_stream() {
    let got = events(collect("truncated.sse").await);
    assert_eq!(
        got,
        vec![
            ReasoningDelta("Thinking".into()),
            TextDelta("Partial".into()),
            Finish(FinishReason::Unknown),
        ]
    );
}

#[tokio::test]
async fn idle_timeout() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 64 * 1024];
        let _ = sock.read(&mut buf).await;
        let chunk = fixture("ultra_plain.sse")
            .lines()
            .next()
            .unwrap()
            .to_owned();
        let head =
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
        sock.write_all(format!("{head}{chunk}\n\n").as_bytes())
            .await
            .unwrap();
        // Stall with the connection open.
        tokio::time::sleep(Duration::from_secs(30)).await;
    });

    let mut stream = provider(&format!("http://{addr}"), 200)
        .stream_chat(request())
        .await
        .unwrap();
    assert_eq!(stream.next().await, Some(Ok(ReasoningDelta("The".into()))));
    let start = Instant::now();
    assert_eq!(
        stream.next().await,
        Some(Err(ProviderError::StreamIdle { ms: 200 }))
    );
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(stream.next().await, None);
}

#[tokio::test]
async fn thought_block_split_across_chunks_is_reasoning() {
    let got = events(collect("thought_split.sse").await);
    assert_eq!(
        got,
        vec![
            ReasoningDelta("\nThe user".into()),
            ReasoningDelta(" reported.".into()),
            TextDelta("Final answer.".into()),
            Finish(FinishReason::Stop),
        ]
    );
}

#[tokio::test]
async fn thought_only_answer_has_no_text() {
    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"<|channel>thought\\nhmm<channel|>\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
    let got = events(collect_body(body.to_owned()).await);
    assert_eq!(
        got,
        vec![ReasoningDelta("\nhmm".into()), Finish(FinishReason::Stop)]
    );
}

const BOLT: &str = "nvidia/nemotron-3.5-bolt-e4b";

/// Stream an SSE body as Bolt, which never sends `reasoning_content` (T11-001).
async fn collect_bolt(body: String) -> Vec<Result<hae_provider::ProviderEvent, ProviderError>> {
    let server = sse_server(body).await;
    let mut req = request();
    req.model = BOLT.into();
    provider(&server.uri(), 5_000)
        .stream_chat(req)
        .await
        .unwrap()
        .collect()
        .await
}

#[tokio::test]
async fn bolt_close_only_block_is_reasoning() {
    let got = events(collect_bolt(fixture("thought_close_only.sse")).await);
    assert_eq!(
        got,
        vec![
            ReasoningDelta("Let me check the tests.".into()),
            TextDelta("Done.".into()),
            Finish(FinishReason::Stop),
        ]
    );
}

#[tokio::test]
async fn bolt_close_only_thought_is_an_empty_answer() {
    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"Let me think.<channel|>\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
    let got = events(collect_bolt(body.to_owned()).await);
    assert_eq!(
        got,
        vec![
            ReasoningDelta("Let me think.".into()),
            Finish(FinishReason::Stop)
        ]
    );
}

#[tokio::test]
async fn reasoning_model_streams_text_per_chunk() {
    // Ultra streams `reasoning_content`, so its content is never held: one TextDelta per chunk.
    let body = concat!(
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Thinking\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\" there\"},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n",
    );
    let got = events(collect_body(body.to_owned()).await);
    assert_eq!(
        got,
        vec![
            ReasoningDelta("Thinking".into()),
            TextDelta("Hel".into()),
            TextDelta("lo".into()),
            TextDelta(" there".into()),
            Finish(FinishReason::Stop),
        ]
    );
}

/// PV0: a non-Nemotron model's stream (the shape measured on MiniMax M3.1 Flash, providers.md
/// §2.3, sanitised): reasoning, two parallel calls, usage with `cached_tokens`.
#[tokio::test]
async fn other_model_stream_with_parallel_tool_calls() {
    let server = sse_server(fixture("other_model_tool_calls.sse")).await;
    let mut req = request();
    req.model = "minimaxai/minimax-m3.1-flash".into();
    let items: Vec<_> = provider(&server.uri(), 5_000)
        .stream_chat(req)
        .await
        .unwrap()
        .collect()
        .await;
    let read = |id: &str, path: &str| {
        ToolCall(ToolCall {
            id: id.into(),
            name: "read".into(),
            arguments: format!("{{\"path\": \"{path}\"}}"),
        })
    };
    assert_eq!(
        events(items),
        vec![
            ReasoningDelta("Both files at once.".into()),
            read("call-0a1b2c3d4e5f", "a.txt"),
            read("call-6a7b8c9d0e1f", "b.txt"),
            Usage(Usage {
                prompt_tokens: 312,
                completion_tokens: 71,
                reasoning_tokens: 30,
                total_tokens: 383,
                cached_tokens: 0,
            }),
            Finish(FinishReason::ToolCalls),
        ]
    );
}

/// H11: an `error` event after HTTP 200 (measured on Laguna XS 2.1) is a typed error with the
/// server's message, not "the stream ended before it finished".
#[tokio::test]
async fn error_event_in_a_200_stream_is_a_provider_error() {
    let items = collect("in_stream_error.sse").await;
    assert_eq!(
        items,
        vec![Err(ProviderError::UnsupportedParam {
            names: vec!["reasoning_budget".into()],
            message: "Validation: Unsupported parameter(s): `reasoning_budget`".into(),
        })]
    );
    // Without a status code it is a (retryable) server error; a plain string is its message.
    let body = "data: {\"error\":\"upstream reset\"}\n\n".to_owned();
    assert_eq!(
        collect_body(body).await,
        vec![Err(ProviderError::Server {
            status: 500,
            message: "upstream reset".into(),
        })]
    );
}

/// PV3: reasoning in a field named `reasoning` (OpenRouter, newer Ollama, some vLLM options).
#[tokio::test]
async fn reasoning_field_is_reasoning() {
    let got = events(collect("reasoning_field.sse").await);
    assert_eq!(
        got,
        vec![
            ReasoningDelta("Two files,".into()),
            ReasoningDelta(" read both.".into()),
            TextDelta("Done.".into()),
            Usage(Usage {
                prompt_tokens: 20,
                completion_tokens: 9,
                reasoning_tokens: 5,
                total_tokens: 29,
                cached_tokens: 0,
            }),
            Finish(FinishReason::Stop),
        ]
    );
}

/// PV3: `<think>…</think>` inside the text is reasoning when the profile says so (markers
/// split across chunks), and plain text otherwise.
#[tokio::test]
async fn think_tags_are_split_when_asked() {
    let split = |think_tags: bool| async move {
        let server = sse_server(fixture("think_tags.sse")).await;
        let mut req = request();
        req.reasoning.think_tags = think_tags;
        let items: Vec<_> = provider(&server.uri(), 5_000)
            .stream_chat(req)
            .await
            .unwrap()
            .collect()
            .await;
        let (mut reasoning, mut text) = (String::new(), String::new());
        for event in events(items) {
            match event {
                ReasoningDelta(s) => reasoning.push_str(&s),
                TextDelta(s) => text.push_str(&s),
                _ => {}
            }
        }
        (reasoning, text)
    };
    assert_eq!(
        split(true).await,
        (
            "\nCheck the file first.".to_owned(),
            "\n\nThe file is fine.".to_owned()
        )
    );
    let (reasoning, text) = split(false).await;
    assert_eq!(reasoning, "");
    assert!(text.starts_with("<think>"), "{text}");
}
