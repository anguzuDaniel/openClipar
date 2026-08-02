//! Anthropic Messages API SSE reader.
//!
//! Translates the Anthropic streaming event model into Codex's internal
//! [`ResponseEvent`] stream so the rest of the system is agnostic to the wire
//! protocol. Anthropic streams:
//!
//! - `message_start` — carries the response id and input token usage.
//! - `content_block_start` — opens a `text` or `tool_use` block at an index.
//! - `content_block_delta` — `text_delta` (assistant text) or
//!   `input_json_delta` (tool-call argument fragments, accumulated per index).
//! - `content_block_stop` — closes a block.
//! - `message_delta` — carries `stop_reason` and output token usage.
//! - `message_stop` — end of the response; triggers the final emit.
//! - `ping` — keepalive, ignored.
//! - `error` — surfaced as a stream error.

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

pub fn spawn_anthropic_messages_stream(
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
    let mut state = AnthropicStreamState::default();

    loop {
        let start = Instant::now();
        let response = timeout(idle_timeout, stream.next()).await;
        if let Some(telemetry) = telemetry.as_ref() {
            telemetry.on_sse_poll(&response, start.elapsed());
        }

        let sse = match response {
            Ok(Some(Ok(sse))) => sse,
            Ok(Some(Err(err))) => {
                debug!("Anthropic SSE error: {err:#}");
                let _ = tx_event.send(Err(ApiError::Stream(err.to_string()))).await;
                return;
            }
            Ok(None) => {
                if state.completed {
                    // Already emitted Completed on message_stop.
                } else if state.stop_reason.is_some() {
                    let _ = state.finish(&tx_event).await;
                } else {
                    let _ = tx_event
                        .send(Err(ApiError::Stream(
                            "stream closed before message completion finished".into(),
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

        trace!("Anthropic SSE event: {}", &sse.data);
        if sse.data.trim().is_empty() {
            continue;
        }

        let value: serde_json::Value = match serde_json::from_str(&sse.data) {
            Ok(value) => value,
            Err(err) => {
                debug!(
                    "failed to parse Anthropic SSE event: {err}, data: {}",
                    &sse.data
                );
                continue;
            }
        };

        let event: AnthropicStreamEvent = match serde_json::from_value(value) {
            Ok(event) => event,
            Err(err) => {
                debug!("failed to parse Anthropic stream event: {err}");
                continue;
            }
        };

        if state.apply_event(event, &tx_event).await.is_err() {
            return;
        }
        if state.completed {
            return;
        }
    }
}

#[derive(Debug, Default)]
struct AnthropicStreamState {
    response_id: Option<String>,
    created_sent: bool,
    output_text: String,
    /// Per-index content blocks, keyed by the `index` in `content_block_start`.
    blocks: Vec<Option<ContentBlock>>,
    input_tokens: i64,
    output_tokens: i64,
    stop_reason: Option<String>,
    completed: bool,
}

#[derive(Debug, Clone)]
enum ContentBlock {
    Text,
    ToolUse {
        id: String,
        name: String,
        arguments: String,
    },
}

impl AnthropicStreamState {
    async fn apply_event(
        &mut self,
        event: AnthropicStreamEvent,
        tx_event: &mpsc::Sender<Result<ResponseEvent, ApiError>>,
    ) -> Result<(), ()> {
        match event {
            AnthropicStreamEvent::MessageStart { message } => {
                if self.response_id.is_none() {
                    self.response_id = message.id;
                }
                if let Some(usage) = message.usage {
                    self.input_tokens = usage.input_tokens.unwrap_or(0);
                }
                self.send_created(tx_event).await?;
            }
            AnthropicStreamEvent::ContentBlockStart {
                index,
                content_block,
            } => {
                self.send_created(tx_event).await?;
                let block = match content_block {
                    AnthropicContentBlock::Text { .. } | AnthropicContentBlock::Unknown => {
                        ContentBlock::Text
                    }
                    AnthropicContentBlock::ToolUse { id, name } => ContentBlock::ToolUse {
                        id,
                        name,
                        arguments: String::new(),
                    },
                };
                self.set_block(index, block);
            }
            AnthropicStreamEvent::ContentBlockDelta { index, delta } => match delta {
                AnthropicContentDelta::TextDelta { text } => {
                    self.output_text.push_str(&text);
                    tx_event
                        .send(Ok(ResponseEvent::OutputTextDelta(text)))
                        .await
                        .map_err(|_| ())?;
                }
                AnthropicContentDelta::InputJsonDelta { partial_json } => {
                    if let Some(Some(ContentBlock::ToolUse { id, arguments, .. })) =
                        self.blocks.get_mut(index)
                    {
                        arguments.push_str(&partial_json);
                        let call_id = id.clone();
                        tx_event
                            .send(Ok(ResponseEvent::ToolCallInputDelta {
                                item_id: call_id.clone(),
                                call_id: Some(call_id),
                                delta: partial_json,
                            }))
                            .await
                            .map_err(|_| ())?;
                    }
                }
            },
            AnthropicStreamEvent::ContentBlockStop { .. } => {}
            AnthropicStreamEvent::MessageDelta { delta, usage } => {
                if let Some(stop_reason) = delta.stop_reason {
                    self.stop_reason = Some(stop_reason);
                }
                if let Some(usage) = usage
                    && let Some(output_tokens) = usage.output_tokens
                {
                    self.output_tokens = output_tokens;
                }
            }
            AnthropicStreamEvent::MessageStop => {
                self.finish_ref(tx_event).await?;
                self.completed = true;
            }
            AnthropicStreamEvent::Error { error } => {
                let message = error
                    .message
                    .unwrap_or_else(|| "anthropic stream returned an error".to_string());
                tx_event
                    .send(Err(ApiError::Stream(message)))
                    .await
                    .map_err(|_| ())?;
                return Err(());
            }
            AnthropicStreamEvent::Ping | AnthropicStreamEvent::Other => {}
        }
        Ok(())
    }

    async fn send_created(
        &mut self,
        tx_event: &mpsc::Sender<Result<ResponseEvent, ApiError>>,
    ) -> Result<(), ()> {
        if !self.created_sent {
            tx_event
                .send(Ok(ResponseEvent::Created))
                .await
                .map_err(|_| ())?;
            self.created_sent = true;
        }
        Ok(())
    }

    fn set_block(&mut self, index: usize, block: ContentBlock) {
        if self.blocks.len() <= index {
            self.blocks.resize_with(index + 1, || None);
        }
        self.blocks[index] = Some(block);
    }

    fn token_usage(&self) -> Option<TokenUsage> {
        if self.input_tokens == 0 && self.output_tokens == 0 {
            return None;
        }
        Some(TokenUsage {
            input_tokens: self.input_tokens,
            cached_input_tokens: 0,
            cache_write_input_tokens: 0,
            output_tokens: self.output_tokens,
            reasoning_output_tokens: 0,
            total_tokens: self.input_tokens + self.output_tokens,
        })
    }

    /// Emit the accumulated output items and the terminal `Completed` event.
    async fn finish_ref(
        &self,
        tx_event: &mpsc::Sender<Result<ResponseEvent, ApiError>>,
    ) -> Result<(), ()> {
        if !self.output_text.is_empty() {
            tx_event
                .send(Ok(ResponseEvent::OutputItemDone(ResponseItem::Message {
                    id: None,
                    role: "assistant".to_string(),
                    content: vec![ContentItem::OutputText {
                        text: self.output_text.clone(),
                    }],
                    phase: None,
                    internal_chat_message_metadata_passthrough: None,
                })))
                .await
                .map_err(|_| ())?;
        }

        let mut emitted_tool_call = false;
        for block in self.blocks.iter().flatten() {
            if let ContentBlock::ToolUse {
                id,
                name,
                arguments,
            } = block
            {
                emitted_tool_call = true;
                tx_event
                    .send(Ok(ResponseEvent::OutputItemDone(
                        ResponseItem::FunctionCall {
                            id: None,
                            name: name.clone(),
                            namespace: None,
                            call_id: id.clone(),
                            arguments: arguments.clone(),
                            internal_chat_message_metadata_passthrough: None,
                        },
                    )))
                    .await
                    .map_err(|_| ())?;
            }
        }

        tx_event
            .send(Ok(ResponseEvent::Completed {
                response_id: self
                    .response_id
                    .clone()
                    .unwrap_or_else(|| format!("msg-{}", uuid::Uuid::new_v4().simple())),
                token_usage: self.token_usage(),
                end_turn: Some(!emitted_tool_call),
            }))
            .await
            .map_err(|_| ())?;
        Ok(())
    }

    /// Consuming variant used when the byte stream ends without `message_stop`
    /// but a `stop_reason` was already observed.
    async fn finish(
        self,
        tx_event: &mpsc::Sender<Result<ResponseEvent, ApiError>>,
    ) -> Result<(), ()> {
        self.finish_ref(tx_event).await
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum AnthropicStreamEvent {
    MessageStart {
        message: AnthropicMessageStart,
    },
    ContentBlockStart {
        index: usize,
        content_block: AnthropicContentBlock,
    },
    ContentBlockDelta {
        index: usize,
        delta: AnthropicContentDelta,
    },
    ContentBlockStop {
        #[allow(dead_code)]
        index: usize,
    },
    MessageDelta {
        delta: AnthropicMessageDeltaBody,
        usage: Option<AnthropicUsage>,
    },
    MessageStop,
    Ping,
    Error {
        error: AnthropicError,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
struct AnthropicMessageStart {
    id: Option<String>,
    usage: Option<AnthropicUsage>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum AnthropicContentBlock {
    Text {
        #[serde(default)]
        #[allow(dead_code)]
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum AnthropicContentDelta {
    TextDelta { text: String },
    InputJsonDelta { partial_json: String },
}

#[derive(Debug, Deserialize)]
struct AnthropicMessageDeltaBody {
    stop_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AnthropicUsage {
    #[serde(default)]
    input_tokens: Option<i64>,
    #[serde(default)]
    output_tokens: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct AnthropicError {
    message: Option<String>,
}

#[cfg(test)]
#[path = "anthropic_messages_tests.rs"]
mod tests;
