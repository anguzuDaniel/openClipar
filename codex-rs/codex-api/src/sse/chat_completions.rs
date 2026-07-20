use crate::common::ResponseEvent;
use crate::common::ResponseStream;
use crate::error::ApiError;
use crate::telemetry::SseTelemetry;
use codex_client::ByteStream;
use codex_client::StreamResponse;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ResponseItem;
use codex_protocol::protocol::TokenUsage;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio::time::timeout;
use tracing::debug;
use tracing::trace;

const REQUEST_ID_HEADER: &str = "x-request-id";

pub fn spawn_chat_completions_stream(
    stream_response: StreamResponse,
    idle_timeout: Duration,
    telemetry: Option<Arc<dyn SseTelemetry>>,
) -> ResponseStream {
    let upstream_request_id = stream_response
        .headers
        .get(REQUEST_ID_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let (tx_event, rx_event) = mpsc::channel::<Result<ResponseEvent, ApiError>>(1600);
    tokio::spawn(process_sse(
        stream_response.bytes,
        tx_event,
        idle_timeout,
        telemetry,
    ));

    ResponseStream {
        rx_event,
        upstream_request_id,
    }
}

async fn process_sse(
    stream: ByteStream,
    tx_event: mpsc::Sender<Result<ResponseEvent, ApiError>>,
    idle_timeout: Duration,
    telemetry: Option<Arc<dyn SseTelemetry>>,
) {
    let mut stream = stream.eventsource();
    let mut state = ChatCompletionsStreamState::default();

    loop {
        let start = Instant::now();
        let response = timeout(idle_timeout, stream.next()).await;
        if let Some(telemetry) = telemetry.as_ref() {
            telemetry.on_sse_poll(&response, start.elapsed());
        }

        let sse = match response {
            Ok(Some(Ok(sse))) => sse,
            Ok(Some(Err(err))) => {
                debug!("Chat Completions SSE error: {err:#}");
                let _ = tx_event.send(Err(ApiError::Stream(err.to_string()))).await;
                return;
            }
            Ok(None) => {
                if state.finish_reason.is_some() {
                    let _ = state.finish(&tx_event).await;
                } else {
                    let _ = tx_event
                        .send(Err(ApiError::Stream(
                            "stream closed before chat completion finished".into(),
                        )))
                        .await;
                }
                return;
            }
            Err(_) => {
                let _ = tx_event
                    .send(Err(ApiError::Stream("idle timeout waiting for SSE".into())))
                    .await;
                return;
            }
        };

        trace!("Chat Completions SSE event: {}", &sse.data);
        if sse.data.trim() == "[DONE]" {
            let _ = state.finish(&tx_event).await;
            return;
        }

        let value: serde_json::Value = match serde_json::from_str(&sse.data) {
            Ok(value) => value,
            Err(err) => {
                debug!(
                    "failed to parse Chat Completions SSE event: {err}, data: {}",
                    &sse.data
                );
                continue;
            }
        };
        if let Some(message) = chat_error_message(&value) {
            let _ = tx_event.send(Err(ApiError::Stream(message))).await;
            return;
        }

        let chunk: ChatCompletionChunk = match serde_json::from_value(value) {
            Ok(chunk) => chunk,
            Err(err) => {
                debug!("failed to parse Chat Completions chunk: {err}");
                continue;
            }
        };
        if state.apply_chunk(chunk, &tx_event).await.is_err() {
            return;
        }
    }
}

fn chat_error_message(value: &serde_json::Value) -> Option<String> {
    let error = value.get("error")?;
    let message = error
        .get("message")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("chat completion stream returned an error");
    Some(message.to_string())
}

#[derive(Debug, Default)]
struct ChatCompletionsStreamState {
    response_id: Option<String>,
    created_sent: bool,
    output_text: String,
    tool_calls: Vec<AccumulatedToolCall>,
    usage: Option<TokenUsage>,
    finish_reason: Option<String>,
}

impl ChatCompletionsStreamState {
    async fn apply_chunk(
        &mut self,
        chunk: ChatCompletionChunk,
        tx_event: &mpsc::Sender<Result<ResponseEvent, ApiError>>,
    ) -> Result<(), ()> {
        if self.response_id.is_none() {
            self.response_id = chunk.id;
        }
        if let Some(usage) = chunk.usage {
            self.usage = Some(usage.into());
        }
        if !self.created_sent {
            tx_event
                .send(Ok(ResponseEvent::Created))
                .await
                .map_err(|_| ())?;
            self.created_sent = true;
        }

        for choice in chunk.choices {
            if let Some(content) = choice.delta.content {
                self.output_text.push_str(&content);
                tx_event
                    .send(Ok(ResponseEvent::OutputTextDelta(content)))
                    .await
                    .map_err(|_| ())?;
            }

            for tool_call in choice.delta.tool_calls {
                let accumulated = self.tool_call_mut(tool_call.index);
                if let Some(id) = tool_call.id {
                    accumulated.id = Some(id);
                }
                if let Some(function) = tool_call.function {
                    if let Some(name) = function.name {
                        accumulated.name = Some(name);
                    }
                    if let Some(arguments) = function.arguments {
                        accumulated.arguments.push_str(&arguments);
                        let call_id = accumulated.call_id(tool_call.index);
                        tx_event
                            .send(Ok(ResponseEvent::ToolCallInputDelta {
                                item_id: call_id.clone(),
                                call_id: Some(call_id),
                                delta: arguments,
                            }))
                            .await
                            .map_err(|_| ())?;
                    }
                }
            }

            if let Some(finish_reason) = choice.finish_reason {
                self.finish_reason = Some(finish_reason);
            }
        }

        Ok(())
    }

    fn tool_call_mut(&mut self, index: usize) -> &mut AccumulatedToolCall {
        if self.tool_calls.len() <= index {
            self.tool_calls
                .resize_with(index + 1, AccumulatedToolCall::default);
        }
        &mut self.tool_calls[index]
    }

    async fn finish(
        self,
        tx_event: &mpsc::Sender<Result<ResponseEvent, ApiError>>,
    ) -> Result<(), ()> {
        if !self.output_text.is_empty() {
            tx_event
                .send(Ok(ResponseEvent::OutputItemDone(ResponseItem::Message {
                    id: None,
                    role: "assistant".to_string(),
                    content: vec![ContentItem::OutputText {
                        text: self.output_text,
                    }],
                    phase: None,
                    internal_chat_message_metadata_passthrough: None,
                })))
                .await
                .map_err(|_| ())?;
        }

        let mut emitted_tool_call = false;
        for (index, tool_call) in self.tool_calls.into_iter().enumerate() {
            let call_id = tool_call.call_id(index);
            let Some(name) = tool_call.name else {
                continue;
            };
            emitted_tool_call = true;
            tx_event
                .send(Ok(ResponseEvent::OutputItemDone(
                    ResponseItem::FunctionCall {
                        id: None,
                        name,
                        namespace: None,
                        call_id,
                        arguments: tool_call.arguments,
                        internal_chat_message_metadata_passthrough: None,
                    },
                )))
                .await
                .map_err(|_| ())?;
        }

        tx_event
            .send(Ok(ResponseEvent::Completed {
                response_id: self
                    .response_id
                    .unwrap_or_else(|| format!("chatcmpl-{}", uuid::Uuid::new_v4().simple())),
                token_usage: self.usage,
                end_turn: Some(!emitted_tool_call),
            }))
            .await
            .map_err(|_| ())?;
        Ok(())
    }
}

#[derive(Debug, Default)]
struct AccumulatedToolCall {
    id: Option<String>,
    name: Option<String>,
    arguments: String,
}

impl AccumulatedToolCall {
    fn call_id(&self, index: usize) -> String {
        self.id
            .clone()
            .unwrap_or_else(|| format!("call_chatcmpl_{index}"))
    }
}

#[derive(Debug, Deserialize)]
struct ChatCompletionChunk {
    id: Option<String>,
    #[serde(default)]
    choices: Vec<ChatCompletionChoice>,
    usage: Option<ChatCompletionUsage>,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionChoice {
    #[serde(default)]
    delta: ChatCompletionDelta,
    finish_reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ChatCompletionDelta {
    content: Option<String>,
    #[serde(default)]
    tool_calls: Vec<ChatCompletionToolCallDelta>,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionToolCallDelta {
    index: usize,
    id: Option<String>,
    function: Option<ChatCompletionToolCallFunctionDelta>,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionToolCallFunctionDelta {
    name: Option<String>,
    arguments: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionUsage {
    #[serde(default)]
    prompt_tokens: i64,
    #[serde(default)]
    prompt_tokens_details: ChatCompletionPromptTokensDetails,
    #[serde(default)]
    completion_tokens: i64,
    #[serde(default)]
    completion_tokens_details: ChatCompletionCompletionTokensDetails,
    #[serde(default)]
    total_tokens: i64,
}

impl From<ChatCompletionUsage> for TokenUsage {
    fn from(value: ChatCompletionUsage) -> Self {
        Self {
            input_tokens: value.prompt_tokens,
            cached_input_tokens: value.prompt_tokens_details.cached_tokens,
            cache_write_input_tokens: 0,
            output_tokens: value.completion_tokens,
            reasoning_output_tokens: value.completion_tokens_details.reasoning_tokens,
            total_tokens: value.total_tokens,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct ChatCompletionPromptTokensDetails {
    cached_tokens: i64,
}

#[derive(Debug, Default, Deserialize)]
struct ChatCompletionCompletionTokensDetails {
    reasoning_tokens: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use codex_client::TransportError;
    use futures::TryStreamExt;
    use futures::stream;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    async fn run_sse(events: &[serde_json::Value]) -> Vec<ResponseEvent> {
        let mut body = String::new();
        for event in events {
            body.push_str(&format!("data: {event}\n\n"));
        }
        body.push_str("data: [DONE]\n\n");

        let stream = stream::iter(vec![Result::<bytes::Bytes, std::io::Error>::Ok(
            bytes::Bytes::from(body),
        )])
        .map_err(|err: std::io::Error| TransportError::Network(err.to_string()));
        let (tx, mut rx) = mpsc::channel::<Result<ResponseEvent, ApiError>>(16);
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
    async fn parses_text_chunks() {
        let events = run_sse(&[
            json!({
                "id": "chatcmpl-1",
                "choices": [{"delta": {"content": "hel"}}]
            }),
            json!({
                "id": "chatcmpl-1",
                "choices": [{"delta": {"content": "lo"}, "finish_reason": "stop"}],
                "usage": {
                    "prompt_tokens": 3,
                    "completion_tokens": 2,
                    "total_tokens": 5
                }
            }),
        ])
        .await;

        assert_eq!(events.len(), 5);
        assert!(matches!(events[0], ResponseEvent::Created));
        assert!(matches!(events[1], ResponseEvent::OutputTextDelta(ref delta) if delta == "hel"));
        assert!(matches!(events[2], ResponseEvent::OutputTextDelta(ref delta) if delta == "lo"));
        assert!(matches!(
            events[3],
            ResponseEvent::OutputItemDone(ResponseItem::Message { .. })
        ));
        assert!(matches!(
            events[4],
            ResponseEvent::Completed {
                ref response_id,
                token_usage: Some(TokenUsage {
                    total_tokens: 5,
                    ..
                }),
                end_turn: Some(true),
            } if response_id == "chatcmpl-1"
        ));
    }

    #[tokio::test]
    async fn parses_tool_call_chunks() {
        let events = run_sse(&[
            json!({
                "id": "chatcmpl-2",
                "choices": [{
                    "delta": {
                        "tool_calls": [{
                            "index": 0,
                            "id": "call_1",
                            "type": "function",
                            "function": {
                                "name": "exec_command",
                                "arguments": "{\"cmd\""
                            }
                        }]
                    }
                }]
            }),
            json!({
                "id": "chatcmpl-2",
                "choices": [{
                    "delta": {
                        "tool_calls": [{
                            "index": 0,
                            "function": { "arguments": ":\"date\"}" }
                        }]
                    },
                    "finish_reason": "tool_calls"
                }]
            }),
        ])
        .await;

        assert!(matches!(
            events[1],
            ResponseEvent::ToolCallInputDelta {
                ref call_id,
                ref delta,
                ..
            } if call_id.as_deref() == Some("call_1") && delta == "{\"cmd\""
        ));
        assert!(matches!(
            events[3],
            ResponseEvent::OutputItemDone(ResponseItem::FunctionCall {
                ref name,
                ref arguments,
                ref call_id,
                ..
            }) if name == "exec_command" && arguments == "{\"cmd\":\"date\"}" && call_id == "call_1"
        ));
        assert!(matches!(
            events[4],
            ResponseEvent::Completed {
                end_turn: Some(false),
                ..
            }
        ));
    }
}
