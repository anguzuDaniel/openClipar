//! Anthropic Messages API endpoint (`POST /v1/messages`).
//!
//! This mirrors the OpenAI Chat Completions endpoint but speaks the Anthropic
//! Messages wire format: a top-level `system` string, `user`/`assistant`
//! messages built from content blocks, `tool_use`/`tool_result` blocks for
//! function calling, and a required `max_tokens`. Auth uses the
//! `x-api-key` + `anthropic-version` headers rather than `Authorization:
//! Bearer` (the transport still attaches a Bearer header too, which gateways
//! that expect it will accept).
//!
//! Everything Codex sees downstream is the internal [`ResponseEvent`] stream,
//! so this translation is fully isolated behind the endpoint + SSE modules.

use crate::auth::SharedAuthProvider;
use crate::common::ResponsesApiRequest;
use crate::endpoint::session::EndpointSession;
use crate::error::ApiError;
use crate::provider::Provider;
use crate::requests::Compression;
use crate::requests::headers::build_session_headers;
use crate::requests::headers::insert_header;
use crate::sse::spawn_anthropic_messages_stream;
use crate::telemetry::SseTelemetry;
use codex_client::EncodedJsonBody;
use codex_client::HttpTransport;
use codex_client::RequestCompression;
use codex_client::RequestTelemetry;
use codex_protocol::models::AgentMessageInputContent;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ResponseItem;
use http::HeaderMap;
use http::HeaderValue;
use http::Method;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
use tracing::instrument;

/// Anthropic API version pinned for the Messages API request header.
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Default `max_tokens` when the caller does not provide one. Anthropic
/// requires the field, so we pick a generous ceiling that fits Claude models.
const DEFAULT_MAX_TOKENS: u32 = 8192;

pub struct AnthropicMessagesClient<T: HttpTransport> {
    session: EndpointSession<T>,
    sse_telemetry: Option<Arc<dyn SseTelemetry>>,
}

#[derive(Default)]
pub struct AnthropicMessagesOptions {
    pub session_id: Option<String>,
    pub thread_id: Option<String>,
    pub extra_headers: HeaderMap,
    pub compression: Compression,
}

impl<T: HttpTransport> AnthropicMessagesClient<T> {
    pub fn new(transport: T, provider: Provider, auth: SharedAuthProvider) -> Self {
        Self {
            session: EndpointSession::new(transport, provider, auth),
            sse_telemetry: None,
        }
    }

    pub fn with_telemetry(
        self,
        request: Option<Arc<dyn RequestTelemetry>>,
        sse: Option<Arc<dyn SseTelemetry>>,
    ) -> Self {
        Self {
            session: self.session.with_request_telemetry(request),
            sse_telemetry: sse,
        }
    }

    #[instrument(
        name = "anthropic_messages.stream_request",
        level = "info",
        skip_all,
        fields(
            transport = "anthropic_messages_http",
            http.method = "POST",
            api.path = "v1/messages"
        )
    )]
    pub async fn stream_request(
        &self,
        request: AnthropicMessagesRequest,
        options: AnthropicMessagesOptions,
    ) -> Result<crate::common::ResponseStream, ApiError> {
        let AnthropicMessagesOptions {
            session_id,
            thread_id,
            extra_headers,
            compression,
        } = options;

        let body = EncodedJsonBody::encode(&request).map_err(|err| {
            ApiError::Stream(format!(
                "failed to encode anthropic messages request: {err}"
            ))
        })?;

        let mut headers = extra_headers;
        insert_header(&mut headers, "anthropic-version", ANTHROPIC_VERSION);
        if let Some(ref thread_id) = thread_id {
            insert_header(&mut headers, "x-client-request-id", thread_id);
        }
        headers.extend(build_session_headers(session_id, thread_id));

        let request_compression = match compression {
            Compression::None => RequestCompression::None,
            Compression::Zstd => RequestCompression::Zstd,
        };
        let stream_response = self
            .session
            .stream_encoded_json_with(Method::POST, Self::path(), headers, Some(body), |req| {
                req.headers.insert(
                    http::header::ACCEPT,
                    HeaderValue::from_static("text/event-stream"),
                );
                req.compression = request_compression;
            })
            .await?;

        Ok(spawn_anthropic_messages_stream(
            stream_response,
            self.session.provider().stream_idle_timeout,
            self.sse_telemetry.clone(),
        ))
    }

    fn path() -> &'static str {
        "v1/messages"
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnthropicMessagesRequest {
    pub model: String,
    pub max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    pub messages: Vec<AnthropicMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_choice: Option<Value>,
    pub stream: bool,
}

impl From<ResponsesApiRequest> for AnthropicMessagesRequest {
    fn from(request: ResponsesApiRequest) -> Self {
        let ResponsesApiRequest {
            model,
            instructions,
            input,
            tools,
            tool_choice,
            ..
        } = request;

        let system = (!instructions.trim().is_empty()).then_some(instructions);
        let mut tool_values = tools.unwrap_or_default();

        // Anthropic requires alternating-ish user/assistant turns built from
        // content blocks. We coalesce consecutive blocks with the same role so
        // a function call and its following text land on one assistant message
        // when possible, and tool results group onto a user message.
        let mut messages: Vec<AnthropicMessage> = Vec::new();
        let mut push_block = |role: &str, block: Value| {
            if let Some(last) = messages.last_mut()
                && last.role == role
            {
                last.content.push(block);
                return;
            }
            messages.push(AnthropicMessage {
                role: role.to_string(),
                content: vec![block],
            });
        };

        for item in input {
            match item {
                ResponseItem::AdditionalTools { tools, .. } => tool_values.extend(tools),
                ResponseItem::AgentMessage {
                    author,
                    recipient,
                    content,
                    ..
                } => {
                    let text = content
                        .into_iter()
                        .filter_map(|part| match part {
                            AgentMessageInputContent::InputText { text } => Some(text),
                            AgentMessageInputContent::EncryptedContent { .. } => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    if !text.trim().is_empty() {
                        push_block(
                            "user",
                            json!({ "type": "text", "text": format!("{author} to {recipient}:\n{text}") }),
                        );
                    }
                }
                ResponseItem::Message { role, content, .. } => {
                    let role = anthropic_role(&role);
                    for block in anthropic_content_blocks(content) {
                        push_block(role, block);
                    }
                }
                ResponseItem::FunctionCall {
                    name,
                    namespace,
                    arguments,
                    call_id,
                    ..
                } => {
                    push_block(
                        "assistant",
                        tool_use_block(
                            flat_tool_name(namespace.as_deref(), &name),
                            call_id,
                            arguments,
                        ),
                    );
                }
                ResponseItem::CustomToolCall {
                    name,
                    namespace,
                    input,
                    call_id,
                    ..
                } => {
                    push_block(
                        "assistant",
                        tool_use_block(flat_tool_name(namespace.as_deref(), &name), call_id, input),
                    );
                }
                ResponseItem::FunctionCallOutput {
                    call_id, output, ..
                } => {
                    push_block("user", tool_result_block(call_id, output.to_string()));
                }
                ResponseItem::CustomToolCallOutput {
                    call_id, output, ..
                } => {
                    push_block("user", tool_result_block(call_id, output.to_string()));
                }
                ResponseItem::Reasoning { .. }
                | ResponseItem::LocalShellCall { .. }
                | ResponseItem::ToolSearchCall { .. }
                | ResponseItem::ToolSearchOutput { .. }
                | ResponseItem::WebSearchCall { .. }
                | ResponseItem::ImageGenerationCall { .. }
                | ResponseItem::Compaction { .. }
                | ResponseItem::CompactionTrigger { .. }
                | ResponseItem::ContextCompaction { .. }
                | ResponseItem::Other => {}
            }
        }

        let tools = anthropic_tools_from_responses_tools(tool_values);
        let tool_choice = tools.is_some().then(|| anthropic_tool_choice(&tool_choice));

        Self {
            model,
            max_tokens: DEFAULT_MAX_TOKENS,
            system,
            messages,
            tools,
            tool_choice,
            stream: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnthropicMessage {
    pub role: String,
    pub content: Vec<Value>,
}

fn anthropic_role(role: &str) -> &'static str {
    match role {
        "assistant" => "assistant",
        // Anthropic only accepts user/assistant; system text is lifted to the
        // top-level `system` field, and developer notes read as user context.
        _ => "user",
    }
}

fn anthropic_content_blocks(content: Vec<ContentItem>) -> Vec<Value> {
    let mut blocks = Vec::new();
    for item in content {
        match item {
            ContentItem::InputText { text } | ContentItem::OutputText { text } => {
                blocks.push(json!({ "type": "text", "text": text }));
            }
            ContentItem::InputImage { image_url, .. } => {
                if let Some(source) = anthropic_image_source(&image_url) {
                    blocks.push(json!({ "type": "image", "source": source }));
                }
            }
            ContentItem::InputAudio { audio_url } => {
                blocks.push(json!({ "type": "text", "text": format!("[audio: {audio_url}]") }));
            }
        }
    }
    blocks
}

/// Build an Anthropic image source block from a data URL or remote URL.
///
/// Anthropic accepts base64 data URLs (`data:<mime>;base64,<data>`) as a
/// `base64` source, and https URLs as a `url` source. Anything unrecognized is
/// skipped so a malformed image cannot break the whole request.
fn anthropic_image_source(image_url: &str) -> Option<Value> {
    if let Some(rest) = image_url.strip_prefix("data:") {
        let (media_type, data) = rest.split_once(";base64,")?;
        return Some(json!({
            "type": "base64",
            "media_type": media_type,
            "data": data,
        }));
    }
    if image_url.starts_with("http://") || image_url.starts_with("https://") {
        return Some(json!({ "type": "url", "url": image_url }));
    }
    None
}

fn tool_use_block(name: String, call_id: String, arguments: String) -> Value {
    // Anthropic wants the tool input as a JSON object. Codex accumulates
    // arguments as a JSON string; parse it, falling back to an empty object so
    // a malformed fragment does not abort the request.
    let input = serde_json::from_str::<Value>(&arguments).unwrap_or_else(|_| json!({}));
    json!({
        "type": "tool_use",
        "id": call_id,
        "name": name,
        "input": input,
    })
}

fn tool_result_block(call_id: String, content: String) -> Value {
    json!({
        "type": "tool_result",
        "tool_use_id": call_id,
        "content": content,
    })
}

fn flat_tool_name(namespace: Option<&str>, name: &str) -> String {
    match namespace {
        Some(namespace) => format!("{namespace}{name}"),
        None => name.to_string(),
    }
}

fn anthropic_tools_from_responses_tools(tools: Vec<Value>) -> Option<Vec<Value>> {
    let tools = tools
        .into_iter()
        .filter_map(anthropic_tool_from_responses_tool)
        .collect::<Vec<_>>();
    (!tools.is_empty()).then_some(tools)
}

fn anthropic_tool_from_responses_tool(tool: Value) -> Option<Value> {
    if tool.get("type").and_then(Value::as_str) != Some("function") {
        return None;
    }
    let name = tool.get("name").and_then(Value::as_str)?;
    let description = tool
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let input_schema = tool.get("parameters").cloned().unwrap_or_else(|| {
        json!({
            "type": "object",
            "properties": {}
        })
    });
    Some(json!({
        "name": name,
        "description": description,
        "input_schema": input_schema,
    }))
}

/// Map the OpenAI `tool_choice` string onto Anthropic's object form.
fn anthropic_tool_choice(tool_choice: &str) -> Value {
    match tool_choice {
        "required" => json!({ "type": "any" }),
        "none" => json!({ "type": "none" }),
        _ => json!({ "type": "auto" }),
    }
}

#[cfg(test)]
#[path = "anthropic_messages_tests.rs"]
mod tests;
