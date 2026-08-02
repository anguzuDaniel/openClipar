use super::*;
use codex_client::TransportError;
use futures::stream;
use pretty_assertions::assert_eq;
use serde_json::json;

/// Feed a sequence of Anthropic SSE events (as JSON values) through the reader
/// and collect the resulting internal events.
async fn run_sse(events: &[serde_json::Value]) -> Vec<ResponseEvent> {
    let mut body = String::new();
    for event in events {
        let event_type = event
            .get("type")
            .and_then(serde_json::Value::as_str)
            .expect("event has type");
        body.push_str(&format!("event: {event_type}\ndata: {event}\n\n"));
    }

    let stream = stream::iter(vec![Result::<bytes::Bytes, std::io::Error>::Ok(
        bytes::Bytes::from(body),
    )])
    .map(|item| item.map_err(|err: std::io::Error| TransportError::Network(err.to_string())));
    let (tx, mut rx) = mpsc::channel::<Result<ResponseEvent, ApiError>>(64);
    tokio::spawn(process_sse(
        Box::pin(stream),
        tx,
        Duration::from_millis(1000),
        /*telemetry*/ None,
    ));

    let mut out = Vec::new();
    while let Some(event) = rx.recv().await {
        out.push(event.expect("event should parse"));
    }
    out
}

#[tokio::test]
async fn parses_text_stream() {
    let events = run_sse(&[
        json!({ "type": "message_start", "message": { "id": "msg_1", "usage": { "input_tokens": 5 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "hel" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "lo" } }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 2 } }),
        json!({ "type": "message_stop" }),
    ])
    .await;

    assert!(matches!(events[0], ResponseEvent::Created));
    assert!(matches!(events[1], ResponseEvent::OutputTextDelta(ref d) if d == "hel"));
    assert!(matches!(events[2], ResponseEvent::OutputTextDelta(ref d) if d == "lo"));
    assert!(matches!(
        events[3],
        ResponseEvent::OutputItemDone(ResponseItem::Message { .. })
    ));
    assert!(matches!(
        events[4],
        ResponseEvent::Completed {
            ref response_id,
            token_usage: Some(TokenUsage { input_tokens: 5, output_tokens: 2, total_tokens: 7, .. }),
            end_turn: Some(true),
        } if response_id == "msg_1"
    ));
}

#[tokio::test]
async fn parses_tool_call_stream() {
    let events = run_sse(&[
        json!({ "type": "message_start", "message": { "id": "msg_2" } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "tool_use", "id": "toolu_1", "name": "exec_command" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": "{\"cmd\"" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": ":\"date\"}" } }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": 3 } }),
        json!({ "type": "message_stop" }),
    ])
    .await;

    assert!(matches!(events[0], ResponseEvent::Created));
    assert!(matches!(
        events[1],
        ResponseEvent::ToolCallInputDelta { ref call_id, ref delta, .. }
            if call_id.as_deref() == Some("toolu_1") && delta == "{\"cmd\""
    ));
    assert!(matches!(
        events[2],
        ResponseEvent::ToolCallInputDelta { ref delta, .. } if delta == ":\"date\"}"
    ));
    assert!(matches!(
        events[3],
        ResponseEvent::OutputItemDone(ResponseItem::FunctionCall {
            ref name,
            ref arguments,
            ref call_id,
            ..
        }) if name == "exec_command" && arguments == "{\"cmd\":\"date\"}" && call_id == "toolu_1"
    ));
    assert!(matches!(
        events[4],
        ResponseEvent::Completed {
            end_turn: Some(false),
            ..
        }
    ));
}

#[tokio::test]
async fn surfaces_stream_error_event() {
    let mut body = String::new();
    let event = json!({ "type": "error", "error": { "type": "overloaded_error", "message": "overloaded" } });
    body.push_str(&format!("event: error\ndata: {event}\n\n"));
    let stream = stream::iter(vec![Result::<bytes::Bytes, std::io::Error>::Ok(
        bytes::Bytes::from(body),
    )])
    .map(|item| item.map_err(|err: std::io::Error| TransportError::Network(err.to_string())));
    let (tx, mut rx) = mpsc::channel::<Result<ResponseEvent, ApiError>>(64);
    tokio::spawn(process_sse(
        Box::pin(stream),
        tx,
        Duration::from_millis(1000),
        /*telemetry*/ None,
    ));

    let mut saw_error = false;
    while let Some(event) = rx.recv().await {
        if let Err(ApiError::Stream(message)) = event {
            assert_eq!(message, "overloaded");
            saw_error = true;
        }
    }
    assert!(saw_error, "expected a stream error event");
}
